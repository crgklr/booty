//! Finds the game files in what was dropped: files, folders and zip files. Goes by what is inside, not by names alone.

use crate::{Dropped, Refused, drive};
use booty_rom::header::Header;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};
use zip::{ZipArchive, result::ZipError};

/// A game has to fit in the memory of the board that takes it, which is 1 GB at most.
const LARGEST_GAME: u64 = 1 << 30;
const DEPTH: usize = 8;
const MOST_IN_A_ZIP: usize = 10_000;

/// A file that may be a game.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    /// What to call it when talking about it.
    pub from: String,
    pub filename: String,
    pub size: u64,
    pub place: Place,
}

#[derive(Debug, Clone)]
pub(crate) enum Place {
    File(PathBuf),
    InZip { zip: PathBuf, number: usize },
}

impl Candidate {
    /// Hands the content to `read`. Never the whole of it at once.
    pub fn open<T>(&self, read: impl FnOnce(&mut dyn Read) -> T) -> io::Result<T> {
        match &self.place {
            Place::File(path) => Ok(read(&mut File::open(path)?)),
            Place::InZip { zip, number } => {
                let mut zip = ZipArchive::new(io::BufReader::new(File::open(zip)?))?;
                let mut file = zip.by_index(*number)?;
                Ok(read(&mut file))
            }
        }
    }
}

enum Kind {
    Game,
    Zip,
    PackedOtherwise,
    Nothing,
}

/// The candidates in one dropped thing, and what is wrong with the rest of it.
pub(crate) fn look(path: &Path, go_on: &dyn Fn() -> bool) -> (Vec<Candidate>, Vec<Dropped>) {
    let (mut found, mut refused) = (Vec::new(), Vec::new());
    let from = name(path);
    let refuse = |why| Dropped { from: from.clone(), why };
    match fs::metadata(path) {
        // A file manager names what is on a server, a phone or a web page by its address.
        Err(_) if path.is_relative() && path.to_string_lossy().contains("://") => {
            refused.push(refuse(Refused::Elsewhere));
        }
        Err(_) => refused.push(refuse(Refused::Unreadable)),
        Ok(m) if m.is_dir() => {
            folder(path, 0, go_on, &mut found, &mut refused);
            if found.is_empty() && refused.is_empty() && go_on() {
                refused.push(refuse(Refused::Empty));
            }
        }
        Ok(m) => match kind(path, m.len()) {
            Ok(Kind::Nothing) => refused.push(refuse(Refused::NotAGame)),
            Ok(kind) => file(path, m.len(), kind, &mut found, &mut refused),
            Err(_) => refused.push(refuse(Refused::Unreadable)),
        },
    }
    (found, refused)
}

/// Other people's pictures and papers in a folder are passed over without a word.
fn folder(path: &Path, depth: usize, go_on: &dyn Fn() -> bool, found: &mut Vec<Candidate>, refused: &mut Vec<Dropped>) {
    let Ok(entries) = fs::read_dir(path) else {
        refused.push(Dropped { from: name(path), why: Refused::Unreadable });
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if !go_on() {
            return;
        }
        if name(&path).starts_with(['.', '$']) {
            continue;
        }
        match fs::metadata(&path) {
            Ok(m) if m.is_dir() && depth < DEPTH && !path.is_symlink() => {
                folder(&path, depth + 1, go_on, found, refused)
            }
            Ok(m) if m.is_file() => {
                if let Ok(kind @ (Kind::Game | Kind::Zip)) = kind(&path, m.len()) {
                    file(&path, m.len(), kind, found, refused);
                }
            }
            _ => {}
        }
    }
}

fn file(path: &Path, size: u64, kind: Kind, found: &mut Vec<Candidate>, refused: &mut Vec<Dropped>) {
    let from = name(path);
    let why = match kind {
        Kind::Game => {
            found.push(Candidate { filename: from.clone(), from, size, place: Place::File(path.into()) });
            return;
        }
        Kind::Zip => match zip(path) {
            Ok(inside) if inside.is_empty() => Refused::Empty,
            Ok(inside) => {
                found.extend(inside);
                return;
            }
            Err(why) => why,
        },
        Kind::PackedOtherwise => Refused::PackedOtherwise,
        Kind::Nothing => Refused::NotAGame,
    };
    refused.push(Dropped { from, why });
}

fn zip(path: &Path) -> Result<Vec<Candidate>, Refused> {
    let why = |error| match error {
        ZipError::UnsupportedArchive(text) if text != ZipError::PASSWORD_REQUIRED => Refused::PackedOtherwise,
        ZipError::CompressionMethodNotSupported(_) => Refused::PackedOtherwise,
        _ => Refused::BadZip,
    };
    let open = File::open(path).map_err(|_| Refused::Unreadable)?;
    let mut zip = ZipArchive::new(io::BufReader::new(open)).map_err(why)?;
    let mut found = Vec::new();
    for number in 0..zip.len().min(MOST_IN_A_ZIP) {
        let mut file = zip.by_index(number).map_err(why)?;
        let inner = file.name().map_err(why)?.replace('\\', "/");
        let filename = inner.rsplit('/').next().unwrap_or_default().to_owned();
        let size = file.size();
        if !file.is_file() || filename.starts_with(['.', '$']) || filename.is_empty() {
            continue;
        }
        let mut start = [0; Header::LENGTH];
        let have = drive::fill(&mut file, &mut start).map_err(|_| Refused::BadZip)?;
        if is_game(&filename, &start[..have], size) {
            let from = format!("{}: {filename}", name(path));
            found.push(Candidate { from, filename, size, place: Place::InZip { zip: path.into(), number } });
        }
    }
    Ok(found)
}

fn kind(path: &Path, size: u64) -> io::Result<Kind> {
    let mut start = [0; Header::LENGTH];
    let have = drive::fill(&mut File::open(path)?, &mut start)?;
    let start = &start[..have];
    Ok(match start {
        _ if is_game(&name(path), start, size) => Kind::Game,
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] => Kind::Zip,
        [b'7', b'z', 0xBC, 0xAF, ..] | [b'R', b'a', b'r', b'!', ..] | [0x1F, 0x8B, ..] => Kind::PackedOtherwise,
        _ => Kind::Nothing,
    })
}

/// Some systems' games have no label, so a filename that says game file is worth a closer look.
fn is_game(filename: &str, start: &[u8], size: u64) -> bool {
    let named = Path::new(filename).extension().is_some_and(|e| e.eq_ignore_ascii_case("bin"));
    size <= LARGEST_GAME && (named || start.len() == Header::LENGTH && Header::new(start).valid())
}

/// Whether the file ends before the program that its own label describes.
pub(crate) fn is_cut_short(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut start = [0; Header::LENGTH];
    if drive::fill(&mut file, &mut start)? < Header::LENGTH {
        return Ok(true);
    }
    let (header, size) = (Header::new(&start), file.metadata()?.len());
    let program = header.main_executable().map(|e| e.sections).unwrap_or_default();
    Ok(program.iter().any(|s| u64::from(s.offset) + u64::from(s.length) > size))
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
