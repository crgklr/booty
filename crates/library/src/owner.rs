//! The owner's data: favorites, options, play history, cabinets, settings, and what is remembered about each file.
//!
//! Power can go at any instant, so this is SQLite in WAL mode with full sync, and a checked copy is kept from every start.
//! A damaged database never stops Booty: it is set aside, the copy takes its place, and [`OwnerHealth`] says what happened.

use crate::{
    model::GameKey,
    reader::{Damage, Inside},
};
use booty_proto::System;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// Each brings the database up by one version. Never edit one that has shipped: add another.
const MIGRATIONS: [&str; 1] = [include_str!("../migrations/1.sql")];
const FILE: &str = "owner.db";
const COPY: &str = "owner.backup.db";
/// Reads one row of every table, so a database with the right version and missing parts counts as damaged.
const TABLES: [&str; 7] =
    ["favorites", "game_options", "plays", "cabinets", "app_settings", "random_seen", "file_cache"];

#[derive(Debug, thiserror::Error)]
pub enum OwnerError {
    #[error("the owner's data could not be read or saved: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("a folder or file could not be written: {0}")]
    Io(#[from] io::Error),
    #[error("integrity check: {0}")]
    Damaged(String),
    #[error("made by a newer Booty (version {0})")]
    Newer(i64),
}

/// How opening the owner's data went. Booty runs in every case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerHealth {
    Good,
    /// First start: nothing was there.
    New,
    /// It was damaged or missing. The copy from the last good start is in use; `set_aside` holds the damaged file.
    Restored {
        set_aside: Option<PathBuf>,
    },
    /// It was damaged and there was no good copy. Booty started fresh; `set_aside` holds the damaged file.
    StartedOver {
        set_aside: PathBuf,
    },
    /// It cannot be opened or written, so changes last only until Booty stops. The text is for the log.
    NotSaving {
        reason: String,
    },
}

/// The place of a play in the history. It only ever goes up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayResult {
    /// Not finished, or power was lost before the end.
    Sending,
    Loaded,
    Failed,
    Cancelled,
}

impl PlayResult {
    fn word(self) -> &'static str {
        match self {
            Self::Sending => "sending",
            Self::Loaded => "loaded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    fn read(word: &str) -> Self {
        match word {
            "loaded" => Self::Loaded,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Sending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    pub id: PlayId,
    pub key: GameKey,
    pub cabinet: Option<i64>,
    pub result: PlayResult,
    pub bytes_per_second: Option<u64>,
}

/// A cabinet as the owner described it. What it loads at power-on is the cabinet service's to remember.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cabinet {
    /// `None` until it is saved.
    pub id: Option<i64>,
    pub name: String,
    pub system: System,
    /// Empty until one is set.
    pub address: String,
    pub key_chip: bool,
    pub skip_memory_check: bool,
    pub region: Option<String>,
    pub monitor: Option<String>,
}

/// Raise this when the same file would be read differently than before, for example because `crates/rom` learned a new
/// patch. Every file is then read again.
const READING: u32 = 2;

/// What is remembered about a file, good while its size and modified time stay the same.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileFacts {
    pub size: u64,
    /// Nanoseconds since 1970 by the card's clock. Only ever compared for equality.
    pub modified: i64,
    pub contents: Contents,
    pub sha1: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Contents {
    Sound(Inside),
    Damaged(Damage),
}

pub(crate) struct Owner {
    db: Connection,
}

impl Owner {
    pub fn open(folder: &Path) -> (Self, OwnerHealth) {
        match Self::open_saved(folder) {
            Ok(opened) => opened,
            Err(error) => {
                log::error!("owner's data is not being saved: {error}");
                (Self::in_memory(), OwnerHealth::NotSaving { reason: error.to_string() })
            }
        }
    }

    fn open_saved(folder: &Path) -> Result<(Self, OwnerHealth), OwnerError> {
        fs::create_dir_all(folder)?;
        let (file, copy) = (folder.join(FILE), folder.join(COPY));
        let mut set_aside = None;
        // A power cut can leave a file with nothing in it, which SQLite would take for a new database.
        if fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
            match Self::open_file(&file) {
                Ok(owner) => {
                    owner.keep_copy(folder);
                    return Ok((owner, OwnerHealth::Good));
                }
                Err(error) if error.is_damage() => {
                    log::error!("owner.db is damaged: {error}");
                    set_aside = Some(put_aside(folder)?);
                }
                Err(error) => return Err(error),
            }
        }
        if copy.try_exists()? {
            let part = folder.join("owner.part");
            fs::copy(&copy, &part)?;
            File::options().write(true).open(&part)?.sync_all()?; // Windows syncs only what may be written
            fs::rename(&part, &file)?;
            sync_folder(folder)?;
            match Self::open_file(&file) {
                Ok(owner) => return Ok((owner, OwnerHealth::Restored { set_aside })),
                Err(error) if error.is_damage() => {
                    log::error!("the copy of owner.db is damaged too: {error}");
                    let copy = put_aside(folder)?;
                    set_aside.get_or_insert(copy);
                }
                Err(error) => return Err(error),
            }
        }
        let owner = Self::open_file(&file)?;
        sync_folder(folder)?;
        let health = set_aside.map_or(OwnerHealth::New, |set_aside| OwnerHealth::StartedOver { set_aside });
        Ok((owner, health))
    }

    fn open_file(path: &Path) -> Result<Self, OwnerError> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "synchronous", "FULL")?;
        let mode: String = db.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if mode != "wal" {
            log::warn!("owner.db is in {mode} mode: this folder does not support WAL");
        }
        let state: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if state != "ok" {
            return Err(OwnerError::Damaged(state));
        }
        migrate(&mut db)?;
        for table in TABLES {
            db.query_row(&format!("SELECT * FROM {table}"), [], |_| Ok(())).optional()?;
        }
        // Opening can succeed on a card that has gone read-only. Find out now, not at the first favorite.
        db.execute_batch("BEGIN IMMEDIATE; CREATE TABLE can_write(x); DROP TABLE can_write; COMMIT")?;
        Ok(Self { db })
    }

    fn in_memory() -> Self {
        let mut db = Connection::open_in_memory().expect("SQLite can always make an empty database in memory");
        migrate(&mut db).expect("the built-in migrations are tested");
        Self { db }
    }

    /// Keeps the database as it was at this good start. Failing to is not a reason to stop.
    fn keep_copy(&self, folder: &Path) {
        let part = folder.join("owner.backup.part");
        let made = || -> Result<(), OwnerError> {
            if part.try_exists()? {
                fs::remove_file(&part)?;
            }
            self.db.execute("VACUUM INTO ?1", [part.to_string_lossy()])?;
            File::options().write(true).open(&part)?.sync_all()?; // Windows syncs only what may be written
            fs::rename(&part, folder.join(COPY))?;
            sync_folder(folder)?;
            Ok(())
        };
        if let Err(error) = made() {
            log::warn!("no safety copy of owner.db was made: {error}");
        }
    }

    pub fn favorites(&self) -> Result<Vec<GameKey>, OwnerError> {
        let mut query = self.db.prepare("SELECT game FROM favorites ORDER BY position, game")?;
        let rows = query.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows.iter().filter_map(|key| GameKey::parse(key)).collect())
    }

    pub fn save_favorites(&mut self, order: &[GameKey]) -> Result<(), OwnerError> {
        let change = self.db.transaction()?;
        change.execute("DELETE FROM favorites", [])?;
        for (position, key) in order.iter().enumerate() {
            change.execute("INSERT INTO favorites VALUES(?1, ?2)", params![key.to_string(), position as i64])?;
        }
        Ok(change.commit()?)
    }

    pub fn options(&self, key: &GameKey) -> Result<BTreeMap<String, String>, OwnerError> {
        let mut query = self.db.prepare_cached("SELECT name, value FROM game_options WHERE game=?1")?;
        let rows = query.query_map([key.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn save_options(&mut self, key: &GameKey, options: &BTreeMap<String, String>) -> Result<(), OwnerError> {
        let change = self.db.transaction()?;
        change.execute("DELETE FROM game_options WHERE game=?1", [key.to_string()])?;
        for (name, value) in options {
            change.execute("INSERT INTO game_options VALUES(?1, ?2, ?3)", params![key.to_string(), name, value])?;
        }
        Ok(change.commit()?)
    }

    pub fn start_play(&self, key: &GameKey, cabinet: Option<i64>) -> Result<PlayId, OwnerError> {
        self.db.execute("INSERT INTO plays(game, cabinet) VALUES(?1, ?2)", params![key.to_string(), cabinet])?;
        Ok(PlayId(self.db.last_insert_rowid()))
    }

    pub fn finish_play(&self, id: PlayId, result: PlayResult, speed: Option<u64>) -> Result<(), OwnerError> {
        let speed = speed.map(|s| i64::try_from(s).unwrap_or(i64::MAX));
        self.db.execute(
            "UPDATE plays SET result=?2, bytes_per_second=?3 WHERE id=?1",
            params![id.0, result.word(), speed],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn plays(&self, most: usize) -> Result<Vec<Play>, OwnerError> {
        let mut query = self.db.prepare_cached(
            "SELECT id, game, cabinet, result, bytes_per_second FROM plays ORDER BY id DESC LIMIT ?1",
        )?;
        let mut rows = query.query([i64::try_from(most).unwrap_or(i64::MAX)])?;
        let mut plays = Vec::new();
        while let Some(r) = rows.next()? {
            let Some(key) = GameKey::parse(&r.get::<_, String>(1)?) else { continue };
            plays.push(Play {
                id: PlayId(r.get(0)?),
                key,
                cabinet: r.get(2)?,
                result: PlayResult::read(&r.get::<_, String>(3)?),
                bytes_per_second: r.get::<_, Option<i64>>(4)?.and_then(|s| u64::try_from(s).ok()),
            });
        }
        Ok(plays)
    }

    /// Games that loaded, last played first, each once.
    pub fn recent(&self) -> Result<Vec<GameKey>, OwnerError> {
        let mut query = self
            .db
            .prepare_cached("SELECT game FROM plays WHERE result='loaded' GROUP BY game ORDER BY max(id) DESC")?;
        let rows = query.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows.iter().filter_map(|key| GameKey::parse(key)).collect())
    }

    pub fn play_count(&self, key: &GameKey) -> Result<u32, OwnerError> {
        let mut query = self.db.prepare_cached("SELECT count(*) FROM plays WHERE game=?1 AND result='loaded'")?;
        Ok(query.query_row([key.to_string()], |r| r.get(0))?)
    }

    pub fn cabinets(&self) -> Result<Vec<Cabinet>, OwnerError> {
        let mut query = self.db.prepare(
            "SELECT id, name, system, address, key_chip, skip_memory_check, region, monitor FROM cabinets ORDER BY id",
        )?;
        let mut rows = query.query([])?;
        let mut cabinets = Vec::new();
        while let Some(r) = rows.next()? {
            let system: String = r.get(2)?;
            cabinets.push(Cabinet {
                id: r.get(0)?,
                name: r.get(1)?,
                system: serde_json::from_value(system.into()).unwrap_or(System::Naomi),
                address: r.get(3)?,
                key_chip: r.get(4)?,
                skip_memory_check: r.get(5)?,
                region: r.get(6)?,
                monitor: r.get(7)?,
            });
        }
        Ok(cabinets)
    }

    pub fn save_cabinet(&self, cabinet: &Cabinet) -> Result<i64, OwnerError> {
        let system = match cabinet.system {
            System::Naomi => "naomi",
            System::Naomi2 => "naomi2",
            System::Atomiswave => "atomiswave",
            System::Triforce => "triforce",
            System::Chihiro => "chihiro",
        };
        Ok(self.db.query_row(
            "INSERT INTO cabinets VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET name=?2, system=?3, address=?4, key_chip=?5, skip_memory_check=?6, region=?7, monitor=?8 RETURNING id",
            params![
                cabinet.id,
                cabinet.name,
                system,
                cabinet.address,
                cabinet.key_chip,
                cabinet.skip_memory_check,
                cabinet.region,
                cabinet.monitor
            ],
            |r| r.get(0),
        )?)
    }

    pub fn remove_cabinet(&self, id: i64) -> Result<(), OwnerError> {
        self.db.execute("DELETE FROM cabinets WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>, OwnerError> {
        let mut query = self.db.prepare_cached("SELECT value FROM app_settings WHERE name=?1")?;
        Ok(query.query_row([name], |r| r.get(0)).optional()?)
    }

    pub fn save_setting(&self, name: &str, value: &str) -> Result<(), OwnerError> {
        self.db.execute("INSERT OR REPLACE INTO app_settings VALUES(?1, ?2)", [name, value])?;
        Ok(())
    }

    /// Picks one of these games, not yet picked this time round, and never the last one again while there is another.
    pub fn pick(&mut self, from: &[GameKey]) -> Result<Option<GameKey>, OwnerError> {
        let change = self.db.transaction()?;
        let seen: Vec<String> = {
            let mut query = change.prepare("SELECT game FROM random_seen ORDER BY rowid")?;
            query.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        let mut unseen: Vec<&GameKey> = from.iter().filter(|key| !seen.contains(&key.to_string())).collect();
        if unseen.is_empty() {
            let last = seen.last().filter(|_| from.len() > 1);
            for key in from {
                change.execute("DELETE FROM random_seen WHERE game=?1", [key.to_string()])?;
            }
            unseen = from.iter().filter(|key| Some(&key.to_string()) != last).collect();
        }
        if unseen.is_empty() {
            return Ok(None);
        }
        let random: i64 = change.query_row("SELECT random()", [], |r| r.get(0))?;
        let key = unseen[(random.unsigned_abs() % unseen.len() as u64) as usize].clone();
        change.execute("INSERT INTO random_seen VALUES(?1)", [key.to_string()])?;
        change.commit()?;
        Ok(Some(key))
    }

    pub fn files(&self) -> Result<HashMap<String, FileFacts>, OwnerError> {
        let mut query = self.db.prepare("SELECT path, size, modified, facts, sha1 FROM file_cache")?;
        let mut rows = query.query([])?;
        let mut files = HashMap::new();
        while let Some(r) = rows.next()? {
            let (Ok(size), Ok((READING, contents))) =
                (u64::try_from(r.get::<_, i64>(1)?), serde_json::from_str::<(u32, _)>(&r.get::<_, String>(3)?))
            else {
                continue; // written by another version: the file is simply read again
            };
            files.insert(r.get(0)?, FileFacts { size, modified: r.get(2)?, contents, sha1: r.get(4)? });
        }
        Ok(files)
    }

    pub fn remember_files<'a>(
        &mut self,
        changed: impl IntoIterator<Item = (&'a String, &'a FileFacts)>,
        gone: impl IntoIterator<Item = &'a String>,
    ) -> Result<(), OwnerError> {
        let change = self.db.transaction()?;
        for path in gone {
            change.execute("DELETE FROM file_cache WHERE path=?1", [path])?;
        }
        for (path, file) in changed {
            remember(&change, path, file)?;
        }
        Ok(change.commit()?)
    }
}

fn remember(change: &Transaction, path: &str, file: &FileFacts) -> Result<(), OwnerError> {
    let facts = serde_json::to_string(&(READING, &file.contents)).map_err(io::Error::from)?;
    let size = i64::try_from(file.size).unwrap_or(i64::MAX);
    change.prepare_cached("INSERT OR REPLACE INTO file_cache VALUES(?1, ?2, ?3, ?4, ?5)")?.execute(params![
        path,
        size,
        file.modified,
        facts,
        file.sha1
    ])?;
    Ok(())
}

impl OwnerError {
    /// True when the file itself is bad, false when it cannot be reached or written right now or belongs to a newer Booty.
    fn is_damage(&self) -> bool {
        match self {
            Self::Damaged(_) => true,
            Self::Io(_) | Self::Newer(_) => false,
            Self::Database(error) => !matches!(
                error.sqlite_error_code(),
                Some(
                    ErrorCode::CannotOpen
                        | ErrorCode::ReadOnly
                        | ErrorCode::DiskFull
                        | ErrorCode::PermissionDenied
                        | ErrorCode::DatabaseBusy
                        | ErrorCode::DatabaseLocked
                        | ErrorCode::FileLockingProtocolFailed
                        | ErrorCode::OutOfMemory
                )
            ),
        }
    }
}

fn migrate(db: &mut Connection) -> Result<(), OwnerError> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (step, migration) in (1..).zip(MIGRATIONS) {
        if step > version {
            let change = db.transaction()?;
            change.execute_batch(migration)?;
            change.pragma_update(None, "user_version", step)?;
            change.commit()?;
        }
    }
    if version > MIGRATIONS.len() as i64 {
        return Err(OwnerError::Newer(version));
    }
    Ok(())
}

/// Moves a damaged database and its log out of the way. Nothing is deleted.
fn put_aside(folder: &Path) -> Result<PathBuf, OwnerError> {
    let mut n = 1;
    let aside = loop {
        let path = folder.join(format!("owner.damaged-{n}.db"));
        if !path.try_exists()? {
            break path;
        }
        n += 1;
    };
    for end in ["-wal", "-shm", ""] {
        match fs::rename(folder.join(format!("{FILE}{end}")), format!("{}{end}", aside.display())) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    sync_folder(folder)?;
    Ok(aside)
}

/// A new or renamed file survives a power cut only once its folder is on the card too.
/// Windows has no such call for folders and looks after them by itself.
fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(windows) { Ok(()) } else { File::open(folder)?.sync_all() }
}
