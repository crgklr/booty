//! Stretches BOOTY, the card's shared section, to fill the card, and says whether it needs checking.
//!
//! BOOTY is FAT32 with a file table made large enough for the biggest card from the start. Growing it moves no
//! data and rewrites no table: it changes a size in the partition table and the same size in the section's
//! first sector. Every step is one 512-byte sector, written and synced before the next, and what is left to do
//! is worked out from the card itself, never from a note of how far we got. So power can go between any two
//! steps, the section is usable at every point, and running it again finishes the job.
//!
//! The companion app makes SD cards with these same rules, so there the Pi finds nothing left to do.

#[cfg(target_os = "linux")]
pub mod kernel;

use std::{fmt, io};
#[cfg(unix)]
use std::{
    fs::File,
    io::{Seek, SeekFrom},
    os::unix::fs::FileExt,
};

pub const SECTOR: u64 = 512;
/// Partitions end on a whole multiple of this many sectors (4 MiB), a multiple of a card's erase block.
const ALIGN: u64 = 8192;
/// Which entry of the partition table is BOOTY, counting from 0.
const ENTRY: usize = 1;

const FAT32_LBA: u8 = 0x0c;
/// "Not counted": every system then counts the free space itself.
const FREE_UNKNOWN: u32 = u32::MAX;

type Sector = [u8; SECTOR as usize];

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// Not a Booty card. Nothing was written.
    NotBooty(&'static str),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "the SD card cannot be read or written: {e}"),
            Self::NotBooty(why) => write!(f, "this is not a Booty SD card: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A card, or a file standing in for one.
pub trait Card {
    fn sectors(&mut self) -> io::Result<u64>;
    fn read(&mut self, at: u64) -> io::Result<Sector>;
    /// Returns once the sector is on the card.
    fn write(&mut self, at: u64, data: &Sector) -> io::Result<()>;
}

#[cfg(unix)]
impl Card for File {
    fn sectors(&mut self) -> io::Result<u64> {
        Ok(self.seek(SeekFrom::End(0))? / SECTOR)
    }

    fn read(&mut self, at: u64) -> io::Result<Sector> {
        let mut data = [0; SECTOR as usize];
        self.read_exact_at(&mut data, at * SECTOR)?;
        Ok(data)
    }

    fn write(&mut self, at: u64, data: &Sector) -> io::Result<()> {
        self.write_all_at(data, at * SECTOR)?;
        self.sync_all()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Where BOOTY starts and how long it is now, in sectors.
    pub start: u64,
    pub sectors: u64,
    pub grown: bool,
    pub state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Every computer that wrote to it finished properly.
    Clean,
    /// It was pulled out, or lost power, while a computer was writing.
    Dirty,
    /// Not FAT32: damaged, or the owner formatted it as something else.
    Other,
}

/// Stretches BOOTY to the end of the card if it is not there yet.
pub fn grow(card: &mut impl Card, signature: u32) -> Result<Report, Error> {
    let end = card.sectors()? / ALIGN * ALIGN;
    let mut table = card.read(0)?;
    if table[510..] != [0x55, 0xaa] {
        return Err(Error::NotBooty("it has no partition table"));
    }
    if u32_at(&table, 440) != signature {
        return Err(Error::NotBooty("it has another signature"));
    }
    let entry = 446 + 16 * ENTRY;
    let start = u64::from(u32_at(&table, entry + 8));
    let mut sectors = u64::from(u32_at(&table, entry + 12));
    if start == 0 || sectors == 0 {
        return Err(Error::NotBooty("the shared section is missing"));
    }

    let first = card.read(start)?;
    let Some(fat) = Fat32::read(&first) else {
        return Ok(Report { start, sectors, grown: false, state: State::Other });
    };
    let state = fat.state(card, start)?;
    let mut grown = false;

    // The partition first: a section shorter than its partition is normal, the reverse is damage.
    let room = end.saturating_sub(start).min(fat.most_sectors());
    if table[entry + 4] == FAT32_LBA && room > sectors {
        put_u32(&mut table, entry + 12, room as u32);
        card.write(0, &table)?;
        sectors = room;
        grown = true;
    }

    // `most_sectors` keeps this inside the file table, so a section the owner formatted is never stretched
    // past what it can describe.
    let size = sectors.min(fat.most_sectors()) as u32;
    let spare = card.read(start + fat.spare)?;
    let spare_is_ours = Fat32::read(&spare).is_some_and(|s| s.same_shape(&fat));
    if fat.sectors < size || (spare_is_ours && u32_at(&spare, 32) != fat.sectors) {
        let size = size.max(fat.sectors);
        for at in [fat.info, fat.spare + fat.info] {
            let mut info = card.read(start + at)?;
            if info[..4] == *b"RRaA" && info[484..488] == *b"rrAa" && u32_at(&info, 488) != FREE_UNKNOWN {
                put_u32(&mut info, 488, FREE_UNKNOWN);
                card.write(start + at, &info)?;
            }
        }
        // The spare first: while the two differ, the one in use still says the old, correct size.
        if spare_is_ours {
            let mut spare = spare;
            put_u32(&mut spare, 32, size);
            card.write(start + fat.spare, &spare)?;
        }
        let mut first = first;
        put_u32(&mut first, 32, size);
        card.write(start, &first)?;
        grown = true;
    }
    Ok(Report { start, sectors, grown, state })
}

/// Marks BOOTY clean. Only for after a full check has passed: checkers do not all clear both marks.
pub fn mark_clean(card: &mut impl Card, signature: u32) -> Result<(), Error> {
    let report = grow(card, signature)?;
    if report.state != State::Dirty {
        return Ok(());
    }
    let mut first = card.read(report.start)?;
    let Some(fat) = Fat32::read(&first) else { return Ok(()) };
    for copy in 0..fat.tables {
        let at = report.start + fat.reserved + copy * fat.table_sectors;
        let mut table = card.read(at)?;
        let marks = u32_at(&table, 4) | TABLE_CLEAN;
        put_u32(&mut table, 4, marks);
        card.write(at, &table)?;
    }
    first[65] &= !BOOT_DIRTY;
    card.write(report.start, &first)?;
    Ok(())
}

/// Set in the first sector by Linux while a volume is mounted for writing.
const BOOT_DIRTY: u8 = 1;
/// In the second entry of the file table, cleared by Windows and macOS while they write: finished, no errors.
const TABLE_CLEAN: u32 = 0x0c00_0000;

/// The parts of a FAT32 first sector used here.
struct Fat32 {
    sectors: u32,
    per_cluster: u64,
    reserved: u64,
    tables: u64,
    table_sectors: u64,
    info: u64,
    spare: u64,
    dirty: bool,
}

impl Fat32 {
    /// `None` if this is not FAT32 with 512-byte sectors, or its numbers contradict each other.
    fn read(first: &Sector) -> Option<Self> {
        let u16_at = |at: usize| u64::from(u16::from_le_bytes([first[at], first[at + 1]]));
        let fat = Self {
            sectors: u32_at(first, 32),
            per_cluster: u64::from(first[13]),
            reserved: u16_at(14),
            tables: u64::from(first[16]),
            table_sectors: u64::from(u32_at(first, 36)),
            info: u16_at(48),
            spare: u16_at(50),
            dirty: first[65] & BOOT_DIRTY != 0,
        };
        let good = first[510..] == [0x55, 0xaa]
            && first[82..90] == *b"FAT32   "
            && u16_at(11) == SECTOR
            && fat.per_cluster.is_power_of_two()
            && (1..=2).contains(&fat.tables)
            && fat.table_sectors > 0
            && u16_at(17) == 0
            && u16_at(19) == 0
            && u16_at(22) == 0
            && (1..fat.reserved).contains(&fat.info)
            && fat.info < fat.spare
            && fat.spare + fat.info < fat.reserved
            && u64::from(fat.sectors) > fat.data_start();
        good.then_some(fat)
    }

    fn data_start(&self) -> u64 {
        self.reserved + self.tables * self.table_sectors
    }

    /// The longest this section can be with the file table it has.
    fn most_sectors(&self) -> u64 {
        // FAT32 cannot number more clusters than this, and the size field is 32 bits.
        let clusters = (self.table_sectors * SECTOR / 4 - 2).min(0x0fff_fff5);
        (self.data_start() + clusters * self.per_cluster).min(u64::from(u32::MAX))
    }

    fn same_shape(&self, other: &Self) -> bool {
        (self.per_cluster, self.reserved, self.tables, self.table_sectors, self.info, self.spare)
            == (other.per_cluster, other.reserved, other.tables, other.table_sectors, other.info, other.spare)
    }

    fn state(&self, card: &mut impl Card, start: u64) -> io::Result<State> {
        let marks = u32_at(&card.read(start + self.reserved)?, 4);
        Ok(if self.dirty || marks & TABLE_CLEAN != TABLE_CLEAN { State::Dirty } else { State::Clean })
    }
}

fn u32_at(sector: &Sector, at: usize) -> u32 {
    u32::from_le_bytes([sector[at], sector[at + 1], sector[at + 2], sector[at + 3]])
}

fn put_u32(sector: &mut Sector, at: usize, value: u32) {
    sector[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
