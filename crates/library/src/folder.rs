//! Finding and reading the files in the Games folder. Nothing in it is ever written.

use crate::{
    catalog::Catalog,
    matching::{Match, MatchedBy},
    model::GameKey,
    names,
    owner::{Contents, FileFacts},
    reader::{Damage, ReadInside, ReadProblem},
};
use std::{
    collections::HashMap,
    fs::{self, File, Metadata},
    io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// Game files end in one of these. Anything else in the folder is listed in the report and left alone.
const TYPES: [&str; 1] = ["bin"];
/// Folders inside the Games folder are looked into, but not without end.
const DEPTH: usize = 8;

#[derive(Debug, thiserror::Error)]
#[error("the Games folder could not be read: {0}")]
pub struct ScanError(#[from] pub io::Error);

/// Where a scan is, for a progress display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanStep {
    /// This many of the new and changed files have been read.
    Reading { done: usize, of: usize },
    /// The shelf is up to date. Versions that share a title may still be told apart.
    Ready,
    /// Taking fingerprints, which can take a minute for a large file.
    Fingerprints { done: usize, of: usize },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanReport {
    pub files: usize,
    pub games: usize,
    /// Files the catalog does not know. They are on the shelf under their filenames.
    pub unknown: Vec<String>,
    pub damaged: Vec<(String, Damage)>,
    /// Games in the folder more than once: title, then files, the one in use first.
    pub twice: Vec<(String, Vec<String>)>,
    /// Files that are not game files, and folders that could not be opened.
    pub skipped: Vec<String>,
    pub leaning: Vec<Leaning>,
}

/// A file that could be any of several versions, and is taken for this one only because other files are the likelier ones.
/// Without those it would be taken for one of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Leaning {
    pub path: PathBuf,
    pub key: GameKey,
    pub others: Vec<GameKey>,
    /// In small letters. Under one of these it is this version whatever else is there.
    pub filenames: Vec<String>,
}

pub(crate) struct Found {
    /// Its path inside the Games folder, which is also its name in the cache.
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: i64,
}

impl Found {
    pub fn alone(path: &Path, filename: &str) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        let (size, modified) = (metadata.len(), modified(&metadata));
        Ok(Self { name: filename.to_owned(), path: path.to_path_buf(), size, modified })
    }

    pub fn filename(&self) -> String {
        Path::new(&self.name).file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn same_as(&self, facts: &FileFacts) -> bool {
        self.size == facts.size && self.modified == facts.modified
    }
}

/// Every game file in the folder, in name order, and what was passed over.
pub(crate) fn list(folder: &Path) -> Result<(Vec<Found>, Vec<String>), ScanError> {
    let (mut found, mut skipped) = (Vec::new(), Vec::new());
    let mut folders = vec![(folder.to_path_buf(), 0)];
    while let Some((inside, depth)) = folders.pop() {
        let entries = match fs::read_dir(&inside) {
            Ok(entries) => entries,
            Err(error) if depth == 0 => return Err(error.into()),
            Err(error) => {
                log::warn!("{}: {error}", inside.display());
                skipped.push(name_in(folder, &inside));
                continue;
            }
        };
        for entry in entries {
            let path = entry?.path();
            let filename = path.file_name().unwrap_or_default().to_string_lossy();
            // Leftovers that Mac and Windows put on every card.
            if filename.starts_with(['.', '$']) || filename == "System Volume Information" {
                continue;
            }
            let name = name_in(folder, &path);
            match fs::metadata(&path) {
                Ok(m) if m.is_dir() && depth < DEPTH && !path.is_symlink() => folders.push((path, depth + 1)),
                Ok(m) if m.is_file() && is_game_file(&path) => {
                    found.push(Found { name, path, size: m.len(), modified: modified(&m) });
                }
                Err(error) if is_game_file(&path) => {
                    log::warn!("{}: {error}", path.display());
                    found.push(Found { name, path, size: 0, modified: 0 });
                }
                _ => skipped.push(name),
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    skipped.sort();
    Ok((found, skipped))
}

/// Reads one file. The flag says whether the result may be remembered: a failing card is worth another try next time.
pub(crate) fn read(file: &Found, reader: &dyn ReadInside) -> (FileFacts, bool) {
    let (contents, keep) = if file.size == 0 {
        (Contents::Damaged(Damage::Empty), true)
    } else {
        match reader.read(&file.path) {
            Ok(inside) => (Contents::Sound(inside), true),
            Err(ReadProblem::Damaged(damage)) => (Contents::Damaged(damage), true),
            Err(ReadProblem::Io(error)) => {
                log::warn!("{}: {error}", file.path.display());
                (Contents::Damaged(Damage::Unreadable), false)
            }
        }
    };
    (FileFacts { size: file.size, modified: file.modified, contents, sha1: None }, keep)
}

pub(crate) fn fingerprint(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    Ok(booty_rom::sha1(&mut file)?.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Which game a file is, whether or not it is damaged: a damaged file still belongs to a game when its filename is known.
pub(crate) fn identify(catalog: &Catalog, file: &Found, facts: &FileFacts) -> (GameKey, Match) {
    let filename = file.filename();
    let nothing = Default::default();
    let inside = match &facts.contents {
        Contents::Sound(inside) => inside,
        Contents::Damaged(_) => &nothing,
    };
    let mut found = catalog.matcher.find(inside, &filename, file.size, facts.sha1.as_deref());
    if matches!(facts.contents, Contents::Damaged(_)) {
        found.needs_fingerprint = false;
    }
    match found.game.filter(|id| catalog.games.contains_key(id)) {
        Some(id) => (GameKey::Catalog(id), found),
        None => (GameKey::File(filename), Match { by: MatchedBy::Nothing, others: Vec::new(), ..found }),
    }
}

/// [`identify`] for the whole folder. When a file could be any of several versions and its best guess is already there as another file,
/// it takes the next version instead, so both can be played.
pub(crate) fn identify_all(catalog: &Catalog, known: &[(Found, FileFacts)]) -> Vec<(GameKey, MatchedBy)> {
    let found: Vec<_> = known.iter().map(|(file, facts)| identify(catalog, file, facts)).collect();
    let mut taken: HashMap<GameKey, usize> = HashMap::new();
    for (n, (key, _)) in found.iter().enumerate().filter(|(_, (_, m))| m.others.is_empty()) {
        taken.entry(key.clone()).or_insert(n);
    }
    let copy = |a: usize, b: usize| {
        let (a, b) = (&known[a].1, &known[b].1);
        a.size == b.size && (a.sha1.is_none() || b.sha1.is_none() || a.sha1 == b.sha1)
    };
    let choose = |(n, (guess, Match { by, others, .. })): (usize, (GameKey, Match))| {
        let versions = std::iter::once(guess.clone()).chain(others.into_iter().map(GameKey::Catalog));
        let free = |key: &GameKey| taken.get(key).is_none_or(|&other| other == n || copy(n, other));
        let key = versions.into_iter().find(free).unwrap_or(guess);
        taken.entry(key.clone()).or_insert(n);
        (key, by)
    };
    found.into_iter().enumerate().map(choose).collect()
}

pub(crate) fn leaning(catalog: &Catalog, known: &[(Found, FileFacts)]) -> Vec<Leaning> {
    let leans = |((file, facts), (key, _)): (&(Found, FileFacts), (GameKey, MatchedBy))| {
        let (guess, found) = identify(catalog, file, facts);
        let versions = std::iter::once(guess).chain(found.others.into_iter().map(GameKey::Catalog));
        let others: Vec<GameKey> = versions.take_while(|version| *version != key).collect();
        let GameKey::Catalog(id) = key else { return None };
        let names = catalog.matcher.filenames.iter().filter(|(_, game)| **game == id);
        let mut filenames: Vec<String> = names.map(|(name, _)| name.clone()).collect();
        filenames.sort();
        (!others.is_empty()).then(|| Leaning { path: file.path.clone(), key, others, filenames })
    };
    known.iter().zip(identify_all(catalog, known)).filter_map(leans).collect()
}

/// The title of a file nobody knows.
pub fn title_of(filename: &str) -> String {
    let words = names::stem(filename).replace('_', " ");
    let title = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() { filename.to_string() } else { title }
}

fn is_game_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| TYPES.iter().any(|t| e.eq_ignore_ascii_case(t)))
}

fn name_in(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder).unwrap_or(path).to_string_lossy().into_owned()
}

fn modified(metadata: &Metadata) -> i64 {
    let Ok(time) = metadata.modified() else { return 0 };
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    }
}
