//! Everything that can go wrong, named by what a person can do about it.

use serde::{Deserialize, Serialize};

/// The words are plain enough to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum Problem {
    #[error("The SD card was removed. Reconnect it and start again.")]
    CardGone,
    #[error("This is not the SD card you picked. Pick it again.")]
    CardChanged,
    #[error("{0}")]
    Refused(Refusal),
    /// In bytes.
    #[error("This SD card is too small. Booty needs 16 GB or more.")]
    TooSmall { need: u64, have: u64 },
    #[error("This SD card is locked. Slide the small switch on its side the other way.")]
    Locked,
    #[error("Another program is using this SD card. Close it and try again.")]
    InUse,
    #[error("Booty needs your permission to write to the SD card.")]
    NotAllowed,
    /// What was read back is not what was written.
    #[error("This SD card does not keep what is written to it. Use another one.")]
    BadCard,
    #[error("The SD card cannot be written ({0}). Try again, or use another one.")]
    WriteFailed(String),
    #[error("There is not enough room on this SD card.")]
    CardFull,
    #[error("This is not a Booty SD card.")]
    NotBooty,
    /// The SD card is finished, but the computer has not opened it.
    #[error("The SD card is ready. Remove it and reconnect it to add games.")]
    NotOpened,
    #[error("The file cannot be read ({0}).")]
    FileUnreadable(String),
    /// Not what its checksum says, or not compressed as it should be.
    #[error("The file is damaged. Get it again.")]
    FileDamaged,
    /// Whole, but not laid out as this version of the app knows it.
    #[error("This file is not a Booty image that this version of the app can use. Get the newest app and image.")]
    OtherImage,
    /// What has arrived is kept, and trying again goes on from there.
    #[error("The connection was lost. Try again to go on from here.")]
    Offline,
    /// The server's answer, such as 404.
    #[error("The server does not have this file ({0}).")]
    ServerRefused(u16),
    #[error("This computer's disk is full.")]
    ComputerFull,
    /// A part of the app or of the system that does the work is not there.
    #[error("{0} is missing on this computer.")]
    PartMissing(String),
    #[error("Booty is already working on an SD card.")]
    Busy,
    #[error("Canceled.")]
    Canceled,
}

/// Why a drive is never written, whatever anyone asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum Refusal {
    #[error("This drive is not removable.")]
    NotRemovable,
    #[error("This computer runs from this drive.")]
    HoldsSystem,
}
