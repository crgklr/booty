//! The seam to `crates/rom`: what the library needs to know about the inside of a file, and nothing more.

use booty_proto::System;
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

/// Reads what a game file says about itself. Called on the scan thread, once per new or changed file.
pub trait ReadInside: Send + Sync {
    fn read(&self, path: &Path) -> Result<Inside, ReadProblem>;
}

/// A file that is sound but says nothing is `Inside::default()`, not a problem: its filename may still be known.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Inside {
    /// Every title in the file, as written there and in this order: all eight regions' at the front, then the original game's in a conversion.
    /// Lists give one region's title only, so leaving the others out can make a known game unknown.
    pub titles: Vec<String>,
    /// The four-character code in the file. Placeholders such as `ABC0` may be passed on: the catalog does not list them.
    pub serial: Option<String>,
    /// The system the file is made for, when it says so. Used only for games the catalog does not know.
    pub system: Option<System>,
    pub takes: FileTakes,
}

/// What this very file can be given. The service refuses to send a file with anything else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTakes {
    pub unlock: bool,
    pub free_play: bool,
    pub mute_attract: bool,
    /// The game's own settings can be changed.
    pub settings: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadProblem {
    /// The file itself is bad. Remembered until the file changes.
    #[error(transparent)]
    Damaged(#[from] Damage),
    /// The card or the system failed. Tried again at the next scan.
    #[error("the file could not be read: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Damage {
    #[error("the file is empty")]
    Empty,
    #[error("the file is cut short")]
    CutShort,
    #[error("the file could not be read")]
    Unreadable,
    /// The text is for the log, never for the screen.
    #[error("{0}")]
    Other(String),
}
