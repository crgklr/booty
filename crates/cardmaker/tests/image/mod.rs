//! An image laid out like the real one, but small.

use std::io::{Cursor, Write};

const MIB: usize = 1 << 20;
/// The signature every real Booty image has.
pub const BOOTY: u32 = 0xb007_1e5d;
/// Where the two sections start, and where BOOTY GAMES ends in the image's table, in MiB.
const START: usize = 4;
pub const GAMES: usize = 44;
pub const FIRST_END: usize = 13312;
/// How long the image is. On Windows the helper goes on writing while the hook runs, so there must be enough to write
/// for many seconds.
const LENGTH: usize = GAMES + if cfg!(windows) { 1900 } else { 140 };
const CLUSTER: usize = 32 << 10;
/// Room in the file table for 512 GB, like the real one.
const MOST_CLUSTERS: usize = 16_777_214;

/// Cannot be compressed, and is the same each time.
pub fn noise(length: usize) -> Vec<u8> {
    let mut x = 88_172_645_463_325_252_u64;
    let next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x.to_le_bytes()
    };
    std::iter::repeat_with(next).flatten().take(length).collect()
}

/// `signature` tells two apart. With `far`, BOOTY GAMES has no room for files before the place where the image's own
/// table lets it end.
pub fn image(signature: u32, far: bool) -> Vec<u8> {
    with_table(signature, far, MOST_CLUSTERS)
}

/// The same with room in the file table for only so many clusters.
pub fn with_table(signature: u32, far: bool, clusters: usize) -> Vec<u8> {
    let mut disk = vec![0; LENGTH * MIB];
    let sections = [(START, GAMES - START), (GAMES, FIRST_END - GAMES)];
    for (n, (start, size)) in sections.into_iter().enumerate() {
        let entry = &mut disk[446 + n * 16..][..16];
        entry[4] = 0x0c;
        entry[8..12].copy_from_slice(&((start * MIB / 512) as u32).to_le_bytes());
        entry[12..].copy_from_slice(&((size * MIB / 512) as u32).to_le_bytes());
    }
    disk[440..444].copy_from_slice(&signature.to_le_bytes());
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);

    let start = &mut disk[START * MIB..GAMES * MIB];
    let sectors = start.len() / 512;
    fill(start, *b"PI-SYSTEM  ", 512, sectors, &[], ("kernel8.img", &noise(30 * MIB)));

    let games = &mut disk[GAMES * MIB..];
    // Eight sectors, two tables, the files.
    let table = (clusters + 2) * 4 / 512;
    let sectors = 8 + 2 * table + clusters * CLUSTER / 512;
    fill(games, *b"BOOTY GAMES", CLUSTER, sectors, &["Games", "Art"], (".booty-version", b"0.1.0\n"));
    let table = u32::from_le_bytes(games[36..40].try_into().unwrap()) as usize;
    // Then it is told that it is smaller, and that nobody has counted its free space.
    for copy in [0, 6 * 512] {
        games[copy + 32..][..4].copy_from_slice(&(((FIRST_END - GAMES) * MIB / 512) as u32).to_le_bytes());
        if games[copy + 512..][..4] == *b"RRaA" {
            games[copy + 512 + 488..][..4].fill(0xff);
        }
    }
    if far {
        let files = (8 + 2 * table) * 512;
        let last = ((FIRST_END - GAMES) * MIB - files) / CLUSTER + 2;
        for copy in [8, 8 + table] {
            for entry in games[copy * 512..][..last * 4].as_chunks_mut::<4>().0.iter_mut().skip(2) {
                if *entry == [0; 4] {
                    // Broken: never to be used.
                    *entry = 0x0fff_fff7_u32.to_le_bytes();
                }
            }
        }
    }
    disk
}

fn fill(
    section: &mut [u8],
    label: [u8; 11],
    cluster: usize,
    sectors: usize,
    folders: &[&str],
    (file, bytes): (&str, &[u8]),
) {
    let mut section = Cursor::new(section);
    let options = fatfs::FormatVolumeOptions::new().volume_label(label).fat_type(fatfs::FatType::Fat32);
    let options = options.bytes_per_cluster(cluster as u32).total_sectors(sectors as u32);
    fatfs::format_volume(&mut section, options).unwrap();
    let system = fatfs::FileSystem::new(&mut section, fatfs::FsOptions::new()).unwrap();
    for folder in folders {
        system.root_dir().create_dir(folder).unwrap();
    }
    system.root_dir().create_file(file).unwrap().write_all(bytes).unwrap();
}
