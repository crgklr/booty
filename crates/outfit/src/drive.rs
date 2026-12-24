//! Writing to the SD card so that pulling it out at any instant leaves whole files, or leftovers that are recognized and cleared away.

use crate::{CardProblem, Space};
use sha1::{Digest, Sha1};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// A name that starts with a point is passed over by the door and by a scan.
const LEFTOVER: &str = ".booty-part-";
/// Left free, for the folders themselves.
const SPARE: u64 = 4_000_000;
pub(crate) const PIECE: usize = 1 << 18;

pub(crate) type Sha1Sum = [u8; 20];

#[derive(Debug, Clone)]
pub(crate) struct Drive {
    root: PathBuf,
}

impl Drive {
    /// `None` when the folder is not a Booty SD card.
    pub fn at(root: &Path) -> Option<Self> {
        let drive = Self { root: root.to_path_buf() };
        drive.there().then_some(drive)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn games(&self) -> PathBuf {
        self.root.join("Games")
    }

    pub fn art(&self) -> PathBuf {
        self.root.join("Art")
    }

    fn there(&self) -> bool {
        self.games().is_dir()
    }

    pub fn space(&self) -> Result<Space, CardProblem> {
        if !self.there() {
            return Err(CardProblem::Gone);
        }
        let space = fs4::statvfs(&self.root).map_err(|error| self.problem(&error))?;
        Ok(Space { free: space.available_space().saturating_sub(SPARE), total: space.total_space() })
    }

    /// What an error while using the SD card means to a person.
    pub fn problem(&self, error: &io::Error) -> CardProblem {
        match error.kind() {
            _ if !self.there() => CardProblem::Gone,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => CardProblem::Full,
            ErrorKind::ReadOnlyFilesystem | ErrorKind::PermissionDenied => CardProblem::ReadOnly,
            _ => CardProblem::Failing(error.to_string()),
        }
    }

    /// Removes what an earlier copy or download left unfinished in Games or in Art. Only Booty's own, and only while
    /// nothing is being written there.
    pub fn clear_leftovers(&self, folder: PathBuf) -> Result<(), CardProblem> {
        let mut folders = vec![folder];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let leftover = entry.file_name().to_string_lossy().starts_with(LEFTOVER);
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && folder.starts_with(self.art()) => folders.push(entry.path()),
                    Ok(kind) if kind.is_file() && leftover => {
                        fs::remove_file(entry.path()).map_err(|error| self.problem(&error))?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Starts a file in a folder on the SD card, under a name of its own.
    pub fn begin(&self, folder: &Path) -> Result<Partial<'_>, CardProblem> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        if !self.there() {
            return Err(CardProblem::Gone);
        }
        let name = format!("{LEFTOVER}{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let path = folder.join(name);
        let file = fs::create_dir_all(folder).and_then(|()| File::create(&path)).map_err(|e| self.problem(&e))?;
        Ok(Partial { drive: self, path, file: Some(file), hash: Sha1::new(), written: 0 })
    }
}

/// A file being written. It is removed again unless it is finished.
pub(crate) struct Partial<'a> {
    drive: &'a Drive,
    path: PathBuf,
    file: Option<File>,
    hash: Sha1,
    written: u64,
}

impl Partial<'_> {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    pub fn write(&mut self, data: &[u8]) -> Result<(), CardProblem> {
        let Some(file) = &mut self.file else { return Err(CardProblem::Failing("written after its end".into())) };
        file.write_all(data).map_err(|error| self.drive.problem(&error))?;
        self.hash.update(data);
        self.written += data.len() as u64;
        Ok(())
    }

    /// Has everything written for good and reads it back. Gives the checksum of the file.
    pub fn settle(&mut self) -> Result<Sha1Sum, CardProblem> {
        let sum = self.hash.clone().finalize().into();
        if let Some(file) = self.file.take() {
            file.sync_all().map_err(|error| self.drive.problem(&error))?;
        }
        let read = File::open(&self.path).and_then(|mut file| booty_rom::sha1(&mut file));
        if read.map_err(|error| self.drive.problem(&error))? == sum {
            Ok(sum)
        } else {
            Err(CardProblem::Failing("what was read back is not what was written".into()))
        }
    }

    /// Gives a settled file its real name.
    pub fn name(self, path: &Path) -> Result<(), CardProblem> {
        fs::rename(&self.path, path).map_err(|error| self.drive.problem(&error))?;
        // Not every system can do this to a folder. Where it cannot, the system does it by itself a little later.
        if let Some(folder) = path.parent().and_then(|folder| File::open(folder).ok()) {
            let _ = folder.sync_all();
        }
        Ok(())
    }
}

impl Drop for Partial<'_> {
    fn drop(&mut self) {
        self.file = None;
        // Gone already when it was named, or with the SD card. Then there is nothing to remove.
        let _ = fs::remove_file(&self.path);
    }
}

/// Whether two files hold the same. `false` when either cannot be read.
pub(crate) fn same(mut one: impl Read, mut other: impl Read, go_on: impl Fn() -> bool) -> bool {
    let (mut a, mut b) = (vec![0; PIECE], vec![0; PIECE]);
    while go_on() {
        let (Ok(x), Ok(y)) = (fill(&mut one, &mut a), fill(&mut other, &mut b)) else { return false };
        if a[..x] != b[..y] {
            return false;
        }
        if x == 0 {
            return true;
        }
    }
    false
}

/// Reads until the buffer is full or the file ends.
pub(crate) fn fill(from: &mut impl Read, into: &mut [u8]) -> io::Result<usize> {
    let mut have = 0;
    while have < into.len() {
        match from.read(&mut into[have..]) {
            Ok(0) => break,
            Ok(count) => have += count,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(have)
}

/// A filename that FAT, Windows and the door all take, ending in `.bin`, as close to the given one as can be.
pub(crate) fn game_filename(name: &str) -> String {
    let path = Path::new(name);
    let game = path.extension().and_then(OsStr::to_str).is_some_and(|e| e.eq_ignore_ascii_case("bin"));
    let stem = if game { path.file_stem().and_then(OsStr::to_str).unwrap_or_default() } else { name };
    let clean: String =
        stem.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).take(100).collect();
    let clean = clean.trim_matches([' ', '.']).trim_start_matches('$');
    let device = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |word: &str| {
        device.strip_prefix(word).is_some_and(|n| n.len() == 1 && n != "0" && n.as_bytes()[0].is_ascii_digit())
    };
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) || numbered("COM") || numbered("LPT");
    match clean {
        "" => "game.bin".into(),
        _ if reserved => format!("_{clean}.bin"),
        _ => format!("{clean}.bin"),
    }
}

/// `name`, or `name (2).bin` and so on when there is a file by that name.
pub(crate) fn free_name(folder: &Path, name: &str) -> String {
    let stem = name.strip_suffix(".bin").unwrap_or(name);
    let others = (2..).map(|n| format!("{stem} ({n}).bin"));
    std::iter::once(name.to_owned()).chain(others).find(|name| !folder.join(name).exists()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_are_safe_everywhere() {
        for (name, safe) in [
            ("doa2.bin", "doa2.bin"),
            ("DOA2.BIN", "DOA2.bin"),
            ("doa2.dat", "doa2.dat.bin"),
            ("What? A: Game*.bin", "What_ A_ Game_.bin"),
            ("con.bin", "_con.bin"),
            ("com1.x.bin", "_com1.x.bin"),
            ("combat.bin", "combat.bin"),
            (".hidden.bin", "hidden.bin"),
            ("$x .bin", "x.bin"),
            ("...bin", "game.bin"),
            ("ぷよぷよ.bin", "ぷよぷよ.bin"),
        ] {
            assert_eq!(game_filename(name), safe, "{name}");
        }
        assert!(game_filename(&"x".repeat(400)).len() < 110);
    }

    #[test]
    fn only_finished_files_stay() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Games")).unwrap();
        let drive = Drive::at(dir.path()).unwrap();
        let (games, art) = (drive.games(), drive.art().join("igdb"));
        let mut partial = drive.begin(&art).unwrap();
        partial.write(b"abc").unwrap();
        partial.settle().unwrap();
        partial.name(&art.join("a.jpg")).unwrap();
        drop(drive.begin(&art).unwrap());
        assert_eq!(fs::read_dir(&art).unwrap().count(), 1);
        // As after a power cut, and something that is not ours.
        fs::write(games.join(".booty-part-1-1"), "x").unwrap();
        fs::write(art.join(".booty-part-1-2"), "x").unwrap();
        fs::write(games.join(".DS_Store"), "x").unwrap();
        drive.clear_leftovers(drive.games()).unwrap();
        drive.clear_leftovers(drive.art()).unwrap();
        assert_eq!((fs::read_dir(&art).unwrap().count(), fs::read_dir(&games).unwrap().count()), (1, 1));
        assert_eq!(free_name(&art, "b.bin"), "b.bin");
        fs::write(art.join("b.bin"), "x").unwrap();
        assert_eq!(free_name(&art, "b.bin"), "b (2).bin");
    }
}
