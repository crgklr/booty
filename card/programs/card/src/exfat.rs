//! BOOTY GAMES as exFAT: laid out at its full size at once, with what belongs on it, by the image's build and by the
//! companion app alike. Also finds a file's place on the SD card, so that the Pi can write inside it without touching
//! anything of the file system.
//!
//! After Microsoft's specification: <https://learn.microsoft.com/windows/win32/fileio/exfat-specification>.

use crate::{Card, SECTOR, u32_at};
use std::{io, ops::Range};

const LABEL: &str = "BOOTY GAMES";
const SERIAL: u32 = 0xb007_1e5d;
/// The specification's own table of capital letters.
const CAPITALS: &[u8] = include_bytes!("upcase.bin");

/// The file table starts 1 MiB in, the clusters at a multiple of 4 MiB: an SD card's own blocks.
const TABLE_AT: u64 = 2048;
const BLOCK: u64 = 8192;
/// 128 KiB, which is what Windows and macOS would choose, in sectors.
const LEAST_CLUSTER: u64 = 256;
/// A Mac reads the whole map of free clusters before it opens the drive, and gives up after 20 seconds. So clusters
/// get larger with the SD card, and there are never more of them than this: up to 128 GB they are 128 KiB.
const MOST_CLUSTERS: u64 = 1 << 20;

const FIRST_CLUSTER: u32 = 2;
const LAST_OF_CHAIN: u32 = u32::MAX;
const VOLUME_DIRTY: u8 = 2;

const ENTRY: usize = 32;
const FILE: u8 = 0x85;
const STREAM: u8 = 0xc0;
const NAME: u8 = 0xc1;
const NAME_PART: usize = 15;
const HIDDEN: u8 = 0x02;
const FOLDER: u8 = 0x10;
const ARCHIVE: u8 = 0x20;
/// Flags of a stream: it has clusters, and they are in one row instead of in the file table.
const HAS_CLUSTERS: u8 = 1;
const IN_ONE_ROW: u8 = 2;

/// A file or folder to put on the drive.
#[derive(Debug, Clone)]
pub struct Node {
    /// Its entries in the folder, but for where its content is.
    entries: Vec<u8>,
    content: Content,
}

#[derive(Debug, Clone)]
pub enum Content {
    File(Vec<u8>),
    Folder(Vec<Node>),
}

impl Node {
    /// `time` is as in FAT: seconds in twos, minutes, hours, day, month and years since 1980, from the lowest bit up.
    /// Names that start with a dot are hidden. `None` if the name is too long or empty.
    pub fn new(name: &str, content: Content, time: u32) -> Option<Self> {
        let letters: Vec<u16> = name.encode_utf16().collect();
        if letters.is_empty() || letters.len() > 255 {
            return None;
        }
        let kind = if matches!(content, Content::Folder(_)) { FOLDER } else { ARCHIVE };
        let parts = letters.len().div_ceil(NAME_PART);
        let mut entries = vec![0; (2 + parts) * ENTRY];
        entries[0] = FILE;
        entries[1] = 1 + parts as u8;
        entries[4] = kind | if name.starts_with('.') { HIDDEN } else { 0 };
        for at in [8, 12, 16] {
            put(&mut entries, at, &time.to_le_bytes());
        }
        // The time is UTC.
        entries[22..25].fill(0x80);
        let stream = &mut entries[ENTRY..];
        stream[0] = STREAM;
        stream[3] = letters.len() as u8;
        put(stream, 4, &name_hash(&letters).to_le_bytes());
        for (part, letters) in letters.chunks(NAME_PART).enumerate() {
            let entry = &mut entries[(2 + part) * ENTRY..][..ENTRY];
            entry[0] = NAME;
            put(entry, 2, &letters.iter().flat_map(|l| l.to_le_bytes()).collect::<Vec<_>>());
        }
        Some(Self { entries, content })
    }

    fn placed(&self, first: u32, length: u64) -> Vec<u8> {
        let mut entries = self.entries.clone();
        let stream = &mut entries[ENTRY..];
        stream[1] = HAS_CLUSTERS;
        put(stream, 8, &length.to_le_bytes());
        put(stream, 20, &first.to_le_bytes());
        put(stream, 24, &length.to_le_bytes());
        let sum = set_sum(&entries);
        put(&mut entries, 2, &sum.to_le_bytes());
        entries
    }
}

/// The first part of a drive of `sectors`, which starts `start` sectors into the SD card: everything up to the end of the
/// last cluster used. What comes after it needs no writing. `None` if so much does not fit.
pub fn make(start: u64, sectors: u64, nodes: &[Node]) -> Option<Vec<u8>> {
    let mut per_cluster = LEAST_CLUSTER;
    while sectors / per_cluster > MOST_CLUSTERS {
        per_cluster *= 2;
    }
    let table_for = |clusters: u64| ((clusters + u64::from(FIRST_CLUSTER)) * 4).div_ceil(SECTOR);
    let heap = (TABLE_AT + table_for(sectors / per_cluster)).next_multiple_of(BLOCK);
    let clusters = sectors.checked_sub(heap)? / per_cluster;

    let mut files = Heap { cluster: (per_cluster * SECTOR) as usize, bytes: Vec::new(), table: vec![0; 2] };
    files.table[0] = 0xffff_fff8;
    files.table[1] = LAST_OF_CHAIN;
    // Filled in when everything has its place.
    let map_length = clusters.div_ceil(8);
    let map = files.add(&vec![0; map_length as usize]);
    let capitals = files.add(CAPITALS);

    let mut root = vec![0; 3 * ENTRY];
    root[0] = 0x83;
    root[1] = LABEL.len() as u8;
    put(&mut root, 2, &LABEL.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let mut system = |n: usize, kind: u8, first: u32, length: u64| {
        let entry = &mut root[n * ENTRY..][..ENTRY];
        entry[0] = kind;
        put(entry, 20, &first.to_le_bytes());
        put(entry, 24, &length.to_le_bytes());
    };
    system(1, 0x81, map, map_length);
    system(2, 0x82, capitals, CAPITALS.len() as u64);
    put(&mut root, 2 * ENTRY + 4, &boot_sum(0, CAPITALS).to_le_bytes());
    let root = files.folder(root, nodes).0;

    if files.table.len() as u64 > clusters + u64::from(FIRST_CLUSTER) {
        return None;
    }
    for (n, _) in files.table.iter().skip(FIRST_CLUSTER as usize).enumerate().filter(|(_, next)| **next != 0) {
        files.bytes[n / 8] |= 1 << (n % 8);
    }

    let mut first = [0; SECTOR as usize];
    put(&mut first, 0, b"\xeb\x76\x90EXFAT   ");
    put(&mut first, 64, &start.to_le_bytes());
    put(&mut first, 72, &sectors.to_le_bytes());
    let numbers = [TABLE_AT, table_for(clusters), heap, clusters, u64::from(root), u64::from(SERIAL)];
    for (n, number) in numbers.into_iter().enumerate() {
        put(&mut first, 80 + n * 4, &u32::try_from(number).ok()?.to_le_bytes());
    }
    first[105] = 1; // Version 1.0
    first[108] = SECTOR.trailing_zeros() as u8;
    first[109] = per_cluster.trailing_zeros() as u8;
    first[110] = 1;
    first[111] = 0x80;
    first[120..510].fill(0xf4);
    put(&mut first, 510, &[0x55, 0xaa]);

    // It, eight that would hold more of a starting program, two that stay empty, the sum of them all. All of it twice.
    let mut boot = first.to_vec();
    boot.resize(12 * SECTOR as usize, 0);
    for n in 1..9 {
        put(&mut boot, n * SECTOR as usize + 508, &[0, 0, 0x55, 0xaa]);
    }
    let (head, sums) = boot.split_at_mut(11 * SECTOR as usize);
    // Without what changes in use: whether it is marked, and how full it is.
    let sum = [&head[..106], &head[108..112], &head[113..]].into_iter().fold(0, boot_sum);
    sums.as_chunks_mut().0.fill(sum.to_le_bytes());

    let heap = heap * SECTOR;
    let mut drive = vec![0; heap as usize];
    put(&mut drive, 0, &boot);
    put(&mut drive, boot.len(), &boot);
    let table: Vec<u8> = files.table.iter().flat_map(|next| next.to_le_bytes()).collect();
    put(&mut drive, (TABLE_AT * SECTOR) as usize, &table);
    drive.append(&mut files.bytes);
    Some(drive)
}

/// The clusters, as they are handed out.
struct Heap {
    cluster: usize,
    bytes: Vec<u8>,
    table: Vec<u32>,
}

impl Heap {
    /// Returns the first cluster, or 0 for nothing at all.
    fn add(&mut self, content: &[u8]) -> u32 {
        // A large file gets blocks of the SD card's to itself.
        if content.len() as u64 >= BLOCK * SECTOR {
            self.fill_up((BLOCK * SECTOR) as usize);
        }
        let first = self.table.len() as u32;
        for n in 1..=content.len().div_ceil(self.cluster) as u32 {
            self.table.push(first + n);
        }
        if content.is_empty() {
            return 0;
        }
        self.table.pop();
        self.table.push(LAST_OF_CHAIN);
        self.bytes.extend(content);
        self.bytes.resize(self.bytes.len().next_multiple_of(self.cluster), 0);
        first
    }

    fn fill_up(&mut self, to: usize) {
        self.bytes.resize(self.bytes.len().next_multiple_of(to), 0);
        self.table.resize(FIRST_CLUSTER as usize + self.bytes.len() / self.cluster, 0);
    }

    /// `entries` are those it has already. Returns its first cluster and its length.
    fn folder(&mut self, mut entries: Vec<u8>, nodes: &[Node]) -> (u32, u64) {
        for node in nodes {
            let (first, length) = match &node.content {
                Content::File(bytes) => (self.add(bytes), bytes.len() as u64),
                Content::Folder(nodes) => self.folder(Vec::new(), nodes),
            };
            entries.extend(node.placed(first, length));
        }
        // An empty one has a cluster too, and all of it must be zeros.
        entries.resize(entries.len().max(1).next_multiple_of(self.cluster), 0);
        (self.add(&entries), entries.len() as u64)
    }
}

/// A drive that is exFAT already, whoever made it.
pub struct ExFat {
    start: u64,
    table: u64,
    heap: u64,
    per_cluster: u64,
    clusters: u32,
    root: u32,
    /// It was pulled out, or lost power, while a computer was writing.
    pub dirty: bool,
}

/// What an entry in a folder points at.
struct Found {
    entries: Vec<u8>,
    name: String,
    folder: bool,
    first: u32,
    length: u64,
    one_row: bool,
}

/// Folders inside folders, at most. A damaged drive may have one inside itself.
const DEEPEST: usize = 16;
/// The largest folder the specification allows.
const LARGEST_FOLDER: u64 = 256 << 20;

impl ExFat {
    /// `None` if there is no exFAT at `start`, or its numbers contradict each other.
    pub fn read(card: &mut impl Card, start: u64) -> io::Result<Option<Self>> {
        let first = card.read(start)?;
        let number = |n: usize| u64::from(u32_at(&first, 80 + n * 4));
        let shift = first[109];
        if first[..11] != *b"\xeb\x76\x90EXFAT   " || first[510..] != [0x55, 0xaa] || first[108] != 9 || shift > 16 {
            return Ok(None);
        }
        let own = Self {
            start,
            table: number(0),
            heap: number(2),
            per_cluster: 1 << shift,
            clusters: u32_at(&first, 92),
            root: u32_at(&first, 96),
            dirty: first[106] & VOLUME_DIRTY != 0,
        };
        let table_end = own.table + (u64::from(own.clusters) + 2) * 4 / SECTOR;
        Ok((own.table >= 24 && table_end <= own.heap && own.has(own.root)).then_some(own))
    }

    /// Takes the mark away. Only for after a full check has passed.
    pub fn mark_clean(&self, card: &mut impl Card) -> io::Result<()> {
        let mut first = card.read(self.start)?;
        first[106] &= !VOLUME_DIRTY;
        card.write(self.start, &first)
    }

    /// Everything on it.
    pub fn nodes(&self, card: &mut impl Card) -> io::Result<Vec<Node>> {
        let root = self.chain(card, self.root, LARGEST_FOLDER)?;
        self.nodes_in(card, &root, 0)
    }

    /// Where the bytes of a file are on the SD card, in order. `None` if there is no such file.
    pub fn place(&self, card: &mut impl Card, path: &[&str]) -> io::Result<Option<Vec<Range<u64>>>> {
        let mut clusters = self.chain(card, self.root, LARGEST_FOLDER)?;
        for (n, name) in path.iter().enumerate() {
            let last = n + 1 == path.len();
            let found = self.folder(card, &clusters)?.into_iter().find(|f| f.name == *name && f.folder != last);
            let Some(found) = found else { return Ok(None) };
            clusters = self.clusters_of(card, &found)?;
            if last {
                let size = self.per_cluster * SECTOR;
                let mut left = found.length;
                let places = clusters.iter().map(|&cluster| {
                    let (at, length) = (self.sector(cluster) * SECTOR, left.min(size));
                    left -= length;
                    at..at + length
                });
                return Ok(Some(places.collect()));
            }
        }
        Ok(None)
    }

    fn nodes_in(&self, card: &mut impl Card, clusters: &[u32], depth: usize) -> io::Result<Vec<Node>> {
        if depth > DEEPEST {
            return Err(damaged());
        }
        let mut nodes = Vec::new();
        for found in self.folder(card, clusters)? {
            let clusters = self.clusters_of(card, &found)?;
            let content = if found.folder {
                Content::Folder(self.nodes_in(card, &clusters, depth + 1)?)
            } else {
                let mut bytes = self.bytes(card, &clusters)?;
                bytes.truncate(found.length as usize);
                Content::File(bytes)
            };
            nodes.push(Node { entries: found.entries, content });
        }
        Ok(nodes)
    }

    fn folder(&self, card: &mut impl Card, clusters: &[u32]) -> io::Result<Vec<Found>> {
        let bytes = self.bytes(card, clusters)?;
        let mut entries = bytes.as_chunks::<ENTRY>().0.iter();
        let mut found = Vec::new();
        while let Some(first) = entries.next().filter(|entry| entry[0] != 0) {
            // The rest are the drive's own, or of files that were deleted.
            if first[0] != FILE {
                continue;
            }
            let more: Vec<_> = entries.by_ref().take(first[1].into()).collect();
            let all: Vec<u8> = [first].into_iter().chain(more).flatten().copied().collect();
            let stream = all.get(ENTRY..2 * ENTRY).filter(|stream| stream[0] == STREAM).ok_or_else(damaged)?;
            if set_sum(&all).to_le_bytes() != all[2..4] {
                return Err(damaged());
            }
            let letters = all[2 * ENTRY..].as_chunks::<ENTRY>().0.iter().filter(|entry| entry[0] == NAME);
            let letters = letters.flat_map(|entry| entry[2..].as_chunks::<2>().0).map(|l| u16::from_le_bytes(*l));
            let letters: Vec<u16> = letters.take(stream[3].into()).collect();
            found.push(Found {
                name: String::from_utf16_lossy(&letters),
                folder: all[4] & FOLDER != 0,
                one_row: stream[1] & IN_ONE_ROW != 0,
                first: u32::from_le_bytes([stream[20], stream[21], stream[22], stream[23]]),
                length: u64::from_le_bytes(stream[24..].try_into().map_err(|_| damaged())?),
                entries: all,
            });
        }
        Ok(found)
    }

    fn clusters_of(&self, card: &mut impl Card, found: &Found) -> io::Result<Vec<u32>> {
        let clusters = if found.length == 0 {
            Vec::new()
        } else if found.one_row {
            let count = u32::try_from(found.length.div_ceil(self.per_cluster * SECTOR)).map_err(|_| damaged())?;
            let end = found.first.checked_add(count).filter(|end| self.has(found.first) && self.has(end - 1));
            (found.first..end.ok_or_else(damaged)?).collect()
        } else {
            self.chain(card, found.first, found.length)?
        };
        let room = clusters.len() as u64 * self.per_cluster * SECTOR;
        if room < found.length { Err(damaged()) } else { Ok(clusters) }
    }

    /// The clusters from `first` on, as many as `length` bytes take, or fewer if they end before.
    fn chain(&self, card: &mut impl Card, first: u32, length: u64) -> io::Result<Vec<u32>> {
        let most = length.div_ceil(self.per_cluster * SECTOR);
        let (mut clusters, mut next) = (Vec::new(), first);
        while (clusters.len() as u64) < most && next != LAST_OF_CHAIN {
            if !self.has(next) || clusters.len() > self.clusters as usize {
                return Err(damaged());
            }
            clusters.push(next);
            let at = u64::from(next) * 4;
            let sector = card.read(self.start + self.table + at / SECTOR)?;
            next = u32_at(&sector, (at % SECTOR) as usize);
        }
        Ok(clusters)
    }

    fn bytes(&self, card: &mut impl Card, clusters: &[u32]) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        for &cluster in clusters {
            for n in 0..self.per_cluster {
                bytes.extend(card.read(self.sector(cluster) + n)?);
            }
        }
        Ok(bytes)
    }

    fn has(&self, cluster: u32) -> bool {
        cluster >= FIRST_CLUSTER && cluster - FIRST_CLUSTER < self.clusters
    }

    fn sector(&self, cluster: u32) -> u64 {
        self.start + self.heap + u64::from(cluster - FIRST_CLUSTER) * self.per_cluster
    }
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the drive for games is damaged")
}

fn put(bytes: &mut [u8], at: usize, part: &[u8]) {
    bytes[at..at + part.len()].copy_from_slice(part);
}

fn boot_sum(sum: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(sum, |sum, &byte| sum.rotate_right(1).wrapping_add(byte.into()))
}

fn small_sum(sum: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(sum, |sum, &byte| sum.rotate_right(1).wrapping_add(byte.into()))
}

/// Of a file's entries, without the sum itself.
fn set_sum(entries: &[u8]) -> u16 {
    small_sum(small_sum(0, &entries[..2]), &entries[4..])
}

fn name_hash(letters: &[u16]) -> u16 {
    letters.iter().fold(0, |sum, &letter| small_sum(sum, &capital(letter).to_le_bytes()))
}

/// In the table, 0xffff and a number stand for that many letters that are their own capitals.
fn capital(letter: u16) -> u16 {
    let mut table = CAPITALS.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair));
    let mut at = 0;
    while let Some(entry) = table.next() {
        let own = if entry == 0xffff { table.next().unwrap_or(0) } else { 0 };
        if own == 0 && at == letter {
            return entry;
        }
        at = at.saturating_add(own.max(1));
        if at > letter {
            break;
        }
    }
    letter
}

#[cfg(test)]
mod tests;
