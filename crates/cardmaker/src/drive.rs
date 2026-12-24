//! What is known about a drive.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Which drive, and which SD card is in it. Everything is compared again just before the first byte is written.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DriveId {
    /// `/dev/sdb`, `/dev/disk4` or `\\.\PhysicalDrive2`.
    pub path: PathBuf,
    /// In bytes.
    pub size: u64,
    pub model: String,
    /// Empty when the drive has none to tell.
    pub serial: String,
    /// The system's own count for this SD card being put in, so that another one in the same reader differs. It stays
    /// until then, except that writing may change it: [`Card::drive`] has the new one.
    pub insertion: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub id: DriveId,
    /// For a person to recognize it by, such as `Generic SD Reader`. Show the size and volumes with it.
    pub name: String,
    pub volumes: Vec<Volume>,
}

/// One section of a drive, as the person sees it on their computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Empty when it has no name.
    pub name: String,
    /// Where it is open, if it is.
    pub mounted: Option<PathBuf>,
}

pub(crate) const START_VOLUME: &str = "PI-SYSTEM";
pub(crate) const GAMES_VOLUME: &str = "BOOTY GAMES";
/// On the games drive, hidden. The image is made with it.
pub(crate) const VERSION_FILE: &str = ".booty-version";

impl Drive {
    /// It already is a Booty SD card. Offer an update first; making it again erases favorites and games.
    pub fn is_booty(&self) -> bool {
        let has = |name| self.volumes.iter().any(|v| v.name == name);
        has(START_VOLUME) && has(GAMES_VOLUME)
    }

    /// It has just been made into one.
    pub fn becomes_booty(&mut self, id: DriveId) {
        self.id = id;
        self.volumes = [START_VOLUME, GAMES_VOLUME].map(|name| Volume { name: name.into(), mounted: None }).into();
    }
}

/// A Booty SD card whose games drive is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub(crate) drive: DriveId,
    pub(crate) games_drive: PathBuf,
}

impl Card {
    pub fn drive(&self) -> &DriveId {
        &self.drive
    }

    /// The top of the BOOTY GAMES drive.
    pub fn games_drive(&self) -> &Path {
        &self.games_drive
    }

    pub fn games(&self) -> PathBuf {
        self.games_drive.join("Games")
    }

    pub fn art(&self) -> PathBuf {
        self.games_drive.join("Art")
    }

    /// Which Booty is on it, such as `0.1.0`: the one it was made with, or a newer one put there since, which the Pi
    /// takes at its next start. `None` if it does not say.
    pub fn version(&self) -> Option<String> {
        let made = fs::read_to_string(self.games_drive.join(VERSION_FILE)).ok();
        let names = fs::read_dir(&self.games_drive).into_iter().flatten().flatten().map(|entry| entry.file_name());
        let added =
            names.filter_map(|name| Some(name.to_str()?.strip_prefix("Booty-")?.strip_suffix(".booty")?.into()));
        added
            .chain(made)
            .filter_map(|text: String| Some((numbers(text.trim())?, text.trim().to_string())))
            .max()
            .map(|v| v.1)
    }
}

/// `1.10.0` is newer than `1.9.0`. `None` if it is not a version.
fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_booty_on_an_sd_card_counts() {
        let folder = std::env::temp_dir().join(format!("booty-version-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let id = DriveId { path: PathBuf::new(), size: 0, model: String::new(), serial: String::new(), insertion: 0 };
        let card = Card { drive: id, games_drive: folder.clone() };
        assert_eq!(card.version(), None);
        fs::write(folder.join(VERSION_FILE), "0.9.0\n").unwrap();
        assert_eq!(card.version(), Some("0.9.0".into()));
        for name in
            ["Booty-0.10.0.booty", "Booty-9.booty.part", "Booty-latest.booty", "Test.booty", "Booty-0.2.0.booty"]
        {
            fs::write(folder.join(name), "").unwrap();
        }
        assert_eq!(card.version(), Some("0.10.0".into()));
        fs::remove_dir_all(folder).unwrap();
    }
}
