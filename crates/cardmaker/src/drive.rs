//! What is known about a drive.

use std::path::{Path, PathBuf};

/// Which drive, and which SD card is in it. Everything is compared again just before the first byte is written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DriveId {
    /// `/dev/sdb`, `/dev/disk4` or `\\.\PhysicalDrive2`.
    pub path: PathBuf,
    /// In bytes.
    pub size: u64,
    pub model: String,
    /// Empty when the drive has none to tell.
    pub serial: String,
    /// The system's own count for this SD card being put in, so that another one in the same reader differs.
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

impl Drive {
    /// It already is a Booty SD card. Offer an update first; making it again erases favorites and games.
    pub fn is_booty(&self) -> bool {
        let has = |name| self.volumes.iter().any(|v| v.name == name);
        has(START_VOLUME) && has(GAMES_VOLUME)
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
}
