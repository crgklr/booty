//! BOOTY GAMES fills the SD card from the start. The image has it at the size that fits every 16 GB SD card; how it is
//! made larger is the Pi's own code, run here on the few places it reads and changes, before anything is written.

use crate::{Problem, Sha256};
use booty_card::{Card, Report, SECTOR, State};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

type Sector = [u8; SECTOR as usize];

/// Bytes to write in place of the image's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Change {
    pub at: u64,
    pub bytes: Vec<u8>,
}

/// Puts the changes in a piece of the image that starts at `from`.
pub(crate) fn apply(changes: &[Change], from: u64, piece: &mut [u8]) {
    for change in changes {
        let place = change.at.checked_sub(from).and_then(|at| usize::try_from(at).ok());
        let place = place.and_then(|at| piece.get_mut(at..at.checked_add(change.bytes.len())?));
        if let Some(place) = place {
            place.copy_from_slice(&change.bytes);
        }
    }
}

/// An image as it will be on one drive.
pub(crate) struct Inside {
    pub size: u64,
    /// Of the image without the changes.
    pub sha256: Sha256,
    pub changes: Vec<Change>,
}

/// The parts of an image that growing looks at, taken as it passes by.
#[derive(Default)]
pub(crate) struct Kept {
    sectors: BTreeMap<u64, Sector>,
    changed: BTreeMap<u64, Sector>,
    /// Where BOOTY GAMES starts, and how far on its file table is.
    start: u64,
    reserved: u64,
    drive: u64,
}

impl Kept {
    /// Takes what is needed of a piece of the image that starts at byte `from`. The pieces come in order, and all but
    /// the last are whole sectors.
    pub fn look(&mut self, from: u64, piece: &[u8]) {
        for (n, sector) in piece.as_chunks().0.iter().enumerate() {
            let at = from / SECTOR + n as u64;
            if at == 0 {
                // The second entry of the table of sections.
                self.start = u64::from(u32::from_le_bytes([sector[470], sector[471], sector[472], sector[473]]));
            } else if self.start == 0 || at < self.start || at > self.start + self.reserved {
                continue;
            } else if at == self.start {
                self.reserved = u64::from(u16::from_le_bytes([sector[14], sector[15]]));
            }
            self.sectors.insert(at, *sector);
        }
    }

    /// What to change so that BOOTY GAMES fills a drive of this many bytes.
    pub fn grow(mut self, drive: u64) -> Result<Vec<Change>, Problem> {
        self.drive = drive / SECTOR;
        // Its checksum was right, so it is somebody's image, but not one of ours.
        let other = Err(Problem::FileDamaged);
        let Some(table) = self.sectors.get(&0) else { return other };
        let signature = u32::from_le_bytes([table[440], table[441], table[442], table[443]]);
        let Ok(Report { start, sectors, state: State::Clean, .. }) = booty_card::grow(&mut self, signature) else {
            return other;
        };
        let need = (start + sectors) * SECTOR;
        if need > drive {
            return Err(Problem::TooSmall { need, have: drive });
        }
        let changes = self.changed.into_iter();
        Ok(changes.map(|(at, bytes)| Change { at: at * SECTOR, bytes: bytes.to_vec() }).collect())
    }
}

impl Card for Kept {
    fn sectors(&mut self) -> io::Result<u64> {
        Ok(self.drive)
    }

    fn read(&mut self, at: u64) -> io::Result<Sector> {
        self.changed.get(&at).or(self.sectors.get(&at)).copied().ok_or(io::ErrorKind::UnexpectedEof.into())
    }

    fn write(&mut self, at: u64, data: &Sector) -> io::Result<()> {
        self.changed.insert(at, *data);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
