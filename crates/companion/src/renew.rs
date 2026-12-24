//! The app replaces itself with a newer one, where it is allowed to: the AppImage on Linux, the app itself on a Mac, and the
//! installer on Windows. Anywhere else the person gets it from the site.

use booty_cardmaker::{Download, Problem, Progress};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

/// What the file with the newest Booty calls this kind of computer.
pub const SYSTEM: &str = if cfg!(target_os = "macos") {
    "mac"
} else if cfg!(windows) {
    "windows"
} else {
    "linux"
};

/// All of it takes a while, so none of it is for the drawing thread, except [`Renew::reopen`].
pub trait Renew: Send + Sync {
    fn fetch(&self, file: &Download, at: Box<dyn FnMut(Progress) + Send>) -> Result<PathBuf, Problem>;
    /// Puts the new one where this one is. This one keeps running.
    fn replace(&self, file: &Path) -> io::Result<()>;
    /// Opens the new one. This one closes right after.
    fn reopen(&self) -> io::Result<()>;
}

/// The app where it is installed.
pub struct Installed {
    /// On Windows the installer knows it.
    #[cfg(not(windows))]
    place: PathBuf,
    downloads: PathBuf,
}

impl Installed {
    /// `None` if it cannot replace itself: it was built here, or runs from a disk image or a folder that is not the
    /// person's to change.
    pub fn find(downloads: PathBuf) -> Option<Self> {
        let place = place(&env::current_exe().ok()?)?;
        can_write(place.parent()?).then_some(Self {
            #[cfg(not(windows))]
            place,
            downloads,
        })
    }
}

impl Installed {
    /// A download is not needed any more. A file that was here before is someone's own.
    fn let_go(&self, file: &Path) {
        if file.starts_with(&self.downloads) {
            let _ = fs::remove_file(file);
        }
    }
}

/// Trying is the only sure way to know.
fn can_write(folder: &Path) -> bool {
    let trial = folder.join(format!(".booty-{}", std::process::id()));
    let can = fs::write(&trial, "").is_ok();
    let _ = fs::remove_file(trial);
    can
}

#[cfg(target_os = "macos")]
fn run(command: &mut Command) -> io::Result<()> {
    let done = command.output()?;
    if done.status.success() {
        return Ok(());
    }
    let name = command.get_program().to_string_lossy().into_owned();
    Err(io::Error::other(format!("{name}: {}", String::from_utf8_lossy(&done.stderr).trim())))
}

/// The AppImage this runs from. Its variables are also there in programs that another AppImage started.
#[cfg(target_os = "linux")]
fn place(program: &Path) -> Option<PathBuf> {
    let image = PathBuf::from(env::var_os("APPIMAGE")?);
    let inside = program.starts_with(env::var_os("APPDIR")?);
    (inside && image.is_file()).then_some(image)
}

/// `Booty.app`. macOS runs an app that was never moved out of the downloads from a place of its own.
#[cfg(target_os = "macos")]
fn place(program: &Path) -> Option<PathBuf> {
    let app = program.ancestors().nth(3)?;
    let elsewhere = app.starts_with("/Volumes") || app.components().any(|part| part.as_os_str() == "AppTranslocation");
    (!elsewhere && app.extension().is_some_and(|kind| kind == "app")).then(|| app.to_path_buf())
}

/// `Booty.exe`, if the installer put it there.
#[cfg(windows)]
fn place(program: &Path) -> Option<PathBuf> {
    program.with_file_name("unins000.exe").is_file().then(|| program.to_path_buf())
}

impl Renew for Installed {
    fn fetch(&self, file: &Download, at: Box<dyn FnMut(Progress) + Send>) -> Result<PathBuf, Problem> {
        booty_cardmaker::fetch(file, &self.downloads, at)
    }

    #[cfg(target_os = "linux")]
    fn replace(&self, file: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        // In the same folder, so that it takes the old one's place in one step.
        let new = self.place.with_file_name(format!(".booty-{}", std::process::id()));
        let done = fs::copy(file, &new)
            .and_then(|_| fs::set_permissions(&new, fs::Permissions::from_mode(0o755)))
            .and_then(|()| fs::File::open(&new)?.sync_all())
            .and_then(|()| fs::rename(&new, &self.place));
        match done {
            Ok(()) => self.let_go(file),
            Err(_) => drop(fs::remove_file(new)),
        }
        done
    }

    #[cfg(target_os = "macos")]
    fn replace(&self, file: &Path) -> io::Result<()> {
        let (new, old) = (self.place.with_file_name(".Booty-new.app"), self.place.with_file_name(".Booty-old.app"));
        let disk = env::temp_dir().join(format!("booty-{}", std::process::id()));
        for left in [&new, &old] {
            if left.exists() {
                fs::remove_dir_all(left)?;
            }
        }
        fs::create_dir_all(&disk)?;
        run(Command::new("/usr/bin/hdiutil")
            .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
            .arg(&disk)
            .arg(file))?;
        let copied = run(Command::new("/usr/bin/ditto").arg(disk.join("Booty.app")).arg(&new));
        let closed = run(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&disk));
        let _ = fs::remove_dir(&disk);
        copied.and(closed)?;
        run(Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(&new))?;
        fs::rename(&self.place, &old)?;
        if let Err(why) = fs::rename(&new, &self.place) {
            fs::rename(&old, &self.place)?;
            return Err(why);
        }
        let _ = fs::remove_dir_all(old);
        self.let_go(file);
        Ok(())
    }

    /// Windows does not let go of a program that runs, so the installer does all of it once this one is closed.
    #[cfg(windows)]
    fn replace(&self, file: &Path) -> io::Result<()> {
        fs::copy(file, self.downloads.join(SETUP))?;
        self.let_go(file);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn reopen(&self) -> io::Result<()> {
        let mut new = Command::new(&self.place);
        for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            new.env_remove(name);
        }
        new.spawn().map(drop)
    }

    #[cfg(target_os = "macos")]
    fn reopen(&self) -> io::Result<()> {
        run(Command::new("/usr/bin/open").arg("-n").arg(&self.place))
    }

    #[cfg(windows)]
    fn reopen(&self) -> io::Result<()> {
        let quiet = ["/SP-", "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/FORCECLOSEAPPLICATIONS", "/REOPEN=1"];
        Command::new(self.downloads.join(SETUP)).args(quiet).spawn().map(drop)
    }
}

#[cfg(windows)]
const SETUP: &str = "Booty-Setup.exe";

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_new_one_takes_the_place_of_the_old_one_and_can_be_started() {
        let folder = env::temp_dir().join(format!("booty-renew-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (place, file) = (folder.join("Booty-x86_64.AppImage"), folder.join("sum"));
        fs::write(&place, "old").unwrap();
        fs::write(&file, "new").unwrap();
        assert!(can_write(&folder) && !can_write(Path::new("/proc")));
        let app = Installed { place: place.clone(), downloads: folder.clone() };
        app.replace(&file).unwrap();
        assert_eq!(fs::read(&place).unwrap(), b"new");
        assert_eq!(fs::metadata(&place).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing is left over");
        assert!(app.replace(&file).is_err());
        assert_eq!(fs::read(&place).unwrap(), b"new");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_built_here_does_not_replace_itself() {
        assert!(Installed::find(env::temp_dir()).is_none());
    }
}

/// Run by hand on a computer that does not matter, with the app at `BOOTY_TEST_APP` and its next version at `BOOTY_TEST_NEW`.
#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "replaces and opens an installed app"]
fn an_installed_app_replaces_itself() {
    let named = |name: &str| PathBuf::from(env::var_os(name).unwrap());
    let app = Installed {
        place: place(&named("BOOTY_TEST_APP").join("Contents/MacOS/booty-companion")).unwrap(),
        downloads: env::temp_dir(),
    };
    app.replace(&named("BOOTY_TEST_NEW")).unwrap();
    app.reopen().unwrap();
}
