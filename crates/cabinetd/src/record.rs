//! What the service remembers through a restart or a power cut: `cabinet.json`.

use booty_proto::{Cabinet, Game, PowerOn};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

/// Far more than a real one needs.
const MAX_SIZE: u64 = 4 << 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub cabinet: Option<Cabinet>,
    pub power_on: PowerOn,
    /// The game Booty last knew to be on the cabinet.
    pub loaded: Option<Loaded>,
    /// A send began to replace `loaded` and never finished, so only the cabinet knows what is there.
    pub interrupted: bool,
    pub last_played: Option<Game>,
    /// Send this as soon as the cabinet comes back on, because its game would not give way.
    pub resume: Option<Game>,
    /// Which start of the computer this was written in.
    pub boot: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loaded {
    pub game: Game,
    /// Checksum of what was sent, unlocks and settings included.
    pub crc: u32,
    /// Someone asked for it, so power-on loading leaves it alone.
    pub by_request: bool,
    /// Seconds until the players are assumed to be gone. No clock is trusted, so this counts down instead.
    pub in_use_left: u64,
}

#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(folder: &Path) -> Self {
        Store { path: folder.join("cabinet.json") }
    }

    /// A missing file is a new start. So is a damaged one, which is set aside to look at later.
    pub fn load(&self) -> io::Result<Record> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Record::default()),
            Err(error) => return Err(error),
        };
        let mut text = Vec::new();
        file.take(MAX_SIZE).read_to_end(&mut text)?;
        match serde_json::from_slice(&text) {
            Ok(record) => Ok(record),
            Err(error) => {
                log::error!("{} is damaged ({error}). Starting without it.", self.path.display());
                fs::rename(&self.path, self.path.with_extension("damaged"))?;
                Ok(Record::default())
            }
        }
    }

    /// Whole or not at all: written beside the old one, synced, then renamed over it.
    pub fn save(&self, record: &Record) -> io::Result<()> {
        let new = self.path.with_extension("new");
        let mut file = File::create(&new)?;
        file.write_all(&serde_json::to_vec_pretty(record)?)?;
        file.sync_all()?;
        fs::rename(&new, &self.path)?;
        // The new name is only safe once the folder is on disk too.
        File::open(self.path.parent().unwrap_or(Path::new(".")))?.sync_all()
    }
}
