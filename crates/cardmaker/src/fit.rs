//! BOOTY GAMES fills the SD card from the start. The image has it at the size that fits every 16 GB SD card. Its files
//! are taken from there, and it is laid out again for the size of the drive, by the same code that made it.

use crate::{Problem, Sha256, file};
use booty_card::{
    Card, SECTOR, Sector,
    exfat::{self, ExFat},
};
use sha2::Digest;
use std::{
    io::{self, Cursor, Read},
    path::Path,
};

/// The image's own BOOTY GAMES is far smaller than this.
const LARGEST: usize = 128 << 20;

/// An image as it will be on one drive.
pub(crate) struct Fitted {
    pub size: u64,
    pub sha256: Sha256,
    /// The first sector, with the table of sections.
    table: Sector,
    /// Where BOOTY GAMES starts, and its first part. What comes after that is empty.
    games_at: u64,
    games: Vec<u8>,
}

impl Fitted {
    /// The image to write, made from the one in the file.
    pub fn open(&self, image: &Path) -> Result<impl Read + Send + use<>, Problem> {
        let mut image = file::uncompressed(image)?;
        image.read_exact(&mut [0; SECTOR as usize]).map_err(|e| Problem::FileUnreadable(e.to_string()))?;
        let between = image.take(self.games_at - SECTOR);
        Ok(Cursor::new(self.table).chain(between).chain(Cursor::new(self.games.clone())))
    }
}

/// Sees an image pass by, piece after piece.
pub(crate) struct Fitting {
    /// In bytes.
    drive: u64,
    table: Sector,
    /// BOOTY GAMES in sectors: its start, and its length on the drive.
    start: u64,
    sectors: u64,
    sum: sha2::Sha256,
    games: Vec<u8>,
}

impl Fitting {
    /// `first` is the image's first sector. An SD card on which BOOTY GAMES ends too early is too small.
    pub fn new(first: Sector, drive: u64) -> Result<Self, Problem> {
        let signature = u32::from_le_bytes([first[440], first[441], first[442], first[443]]);
        // Its checksum was right, so it is somebody's image, but not one of ours.
        let (mut table, start, least) = booty_card::sections(&mut Section { start: 0, bytes: &first }, signature)
            .map_err(|_| Problem::FileDamaged)?;
        let sectors = booty_card::room(drive / SECTOR, start);
        if sectors < least {
            return Err(Problem::TooSmall { need: (start + least) * SECTOR, have: drive });
        }
        booty_card::set_length(&mut table, sectors);
        Ok(Self { drive, table, start, sectors, sum: sha2::Sha256::new(), games: Vec::new() })
    }

    /// The pieces come in order, the first sector among them.
    pub fn look(&mut self, from: u64, piece: &[u8]) -> Result<(), Problem> {
        let games_at = self.start * SECTOR;
        let before = games_at.saturating_sub(from).min(piece.len() as u64) as usize;
        let (before, games) = piece.split_at(before);
        if from == 0 {
            self.sum.update(self.table);
            self.sum.update(before.get(SECTOR as usize..).ok_or(Problem::FileDamaged)?);
        } else {
            self.sum.update(before);
        }
        self.games.extend(games);
        if self.games.len() > LARGEST { Err(Problem::FileDamaged) } else { Ok(()) }
    }

    pub fn finish(mut self) -> Result<Fitted, Problem> {
        let mut own = Section { start: self.start, bytes: &self.games };
        let nodes = ExFat::read(&mut own, self.start).and_then(|exfat| exfat.map(|e| e.nodes(&mut own)).transpose());
        let nodes = nodes.ok().flatten().ok_or(Problem::FileDamaged)?;
        let need = (self.start + self.sectors) * SECTOR;
        let games =
            exfat::make(self.start, self.sectors, &nodes).ok_or(Problem::TooSmall { need, have: self.drive })?;
        self.sum.update(&games);
        let games_at = self.start * SECTOR;
        let size = games_at + games.len() as u64;
        Ok(Fitted { size, sha256: Sha256(self.sum.finalize().into()), table: self.table, games_at, games })
    }
}

/// A part of the image, as a card to read from.
struct Section<'a> {
    start: u64,
    bytes: &'a [u8],
}

impl Card for Section<'_> {
    fn sectors(&mut self) -> io::Result<u64> {
        Ok(self.start + self.bytes.len() as u64 / SECTOR)
    }

    fn read(&mut self, at: u64) -> io::Result<Sector> {
        let sector = at.checked_sub(self.start).and_then(|n| self.bytes.as_chunks().0.get(usize::try_from(n).ok()?));
        sector.copied().ok_or(io::ErrorKind::UnexpectedEof.into())
    }

    fn write(&mut self, _: u64, _: &Sector) -> io::Result<()> {
        Err(io::ErrorKind::ReadOnlyFilesystem.into())
    }
}

#[cfg(test)]
mod tests;
