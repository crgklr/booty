//! Puts a `.booty` file on an SD card. Nothing else there is touched.

use crate::{Problem, Source, Stage, job::Reporter};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

/// The name the file keeps on the SD card.
pub(crate) fn name(from: &Source) -> Result<String, Problem> {
    let name = match from {
        Source::File(path) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        Source::Web(address) => address.rsplit('/').next().unwrap_or_default().into(),
    };
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !name.starts_with('.');
    if plain && name.ends_with(".booty") { Ok(name) } else { Err(Problem::FileDamaged) }
}

/// Copied beside where it belongs, checked, then renamed: the Pi only looks at names that end in `.booty`.
pub(crate) fn copy(file: &Path, games_drive: &Path, name: &str, report: &mut Reporter) -> Result<(), Problem> {
    let part = games_drive.join(format!("{name}.part"));
    let done =
        copy_checked(file, &part, report).and_then(|()| fs::rename(&part, games_drive.join(name)).map_err(on_card));
    match done {
        Ok(()) => sync_folder(games_drive).map_err(on_card),
        Err(problem) => {
            let _ = fs::remove_file(&part);
            Err(problem)
        }
    }
}

fn copy_checked(from: &Path, to: &Path, report: &mut Reporter) -> Result<(), Problem> {
    let here = |e: io::Error| Problem::FileUnreadable(e.to_string());
    let mut source = File::open(from).map_err(here)?;
    let total = source.metadata().map_err(here)?.len();
    let mut target = File::create(to).map_err(on_card)?;
    let (mut done, mut buffer) = (0, vec![0; 1 << 20]);
    loop {
        report.at(Stage::Writing, done, total)?;
        let length = source.read(&mut buffer).map_err(here)?;
        if length == 0 {
            break;
        }
        target.write_all(&buffer[..length]).map_err(on_card)?;
        done += length as u64;
    }
    target.sync_all().map_err(on_card)?;
    forget(&target);
    drop(target);

    let (mut source, mut target) = (File::open(from).map_err(here)?, File::open(to).map_err(on_card)?);
    let (mut done, mut other) = (0, vec![0; 1 << 20]);
    while done < total {
        report.at(Stage::CheckingCard, done, total)?;
        let length = (total - done).min(1 << 20) as usize;
        source.read_exact(&mut buffer[..length]).map_err(here)?;
        target.read_exact(&mut other[..length]).map_err(on_card)?;
        if buffer[..length] != other[..length] {
            return Err(Problem::BadCard);
        }
        done += length as u64;
    }
    report.at(Stage::CheckingCard, total, total)
}

/// So that what is read back comes from the SD card and not from this computer's memory. Only Linux can be told.
fn forget(file: &File) {
    #[cfg(target_os = "linux")]
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
    #[cfg(not(target_os = "linux"))]
    let _ = file;
}

fn sync_folder(folder: &Path) -> io::Result<()> {
    // Windows cannot open a folder this way, and writes names at once on a removable drive.
    if cfg!(unix) { File::open(folder)?.sync_all() } else { Ok(()) }
}

fn on_card(error: io::Error) -> Problem {
    match error.kind() {
        io::ErrorKind::StorageFull => Problem::CardFull,
        io::ErrorKind::ReadOnlyFilesystem => Problem::Locked,
        io::ErrorKind::NotFound => Problem::CardGone,
        _ => Problem::WriteFailed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_new_file_changes() {
        let folder = std::env::temp_dir().join(format!("booty-update-{}", std::process::id()));
        fs::create_dir_all(folder.join("Games")).unwrap();
        fs::write(folder.join("Games/a.bin"), "game").unwrap();
        let file = folder.join("from");
        fs::write(&file, vec![5; 2_500_000]).unwrap();
        copy(&file, &folder, "Booty-1.2.0.booty", &mut Reporter::silent()).unwrap();
        assert_eq!(fs::read(folder.join("Booty-1.2.0.booty")).unwrap(), vec![5; 2_500_000]);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        assert_eq!(copy(&file, &folder.join("gone"), "a.booty", &mut Reporter::silent()), Err(Problem::CardGone));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_name_from_outside_stays_on_the_top_of_the_drive() {
        assert_eq!(name(&Source::Web("https://x.y/z/Booty-1.2.0.booty".into())), Ok("Booty-1.2.0.booty".into()));
        assert_eq!(name(&Source::File("/a/b/Booty-1.booty".into())), Ok("Booty-1.booty".into()));
        for bad in
            ["https://x/..", "https://x/a.img", "https://x/a%2Fb.booty", "https://x/a.booty?b", "", "https://x/.booty"]
        {
            assert_eq!(name(&Source::Web(bad.into())), Err(Problem::FileDamaged));
        }
    }
}
