//! An image laid out like the real one, with less in it.

use booty_card::exfat::{self, Content, Node};
use std::io::{Cursor, Write};

const MIB: usize = 1 << 20;
/// The signature every real Booty image has.
pub const BOOTY: u32 = 0xb007_1e5d;
/// As in card/layout.env, in MiB: where the two sections start, the first one's size, and where BOOTY GAMES ends.
const START: usize = 4;
const START_SIZE: usize = 128;
pub const GAMES: usize = 1284;
pub const FIRST_END: usize = 13312;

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

/// `signature` tells two apart. BOOTY GAMES starts at `games` MiB, which is `GAMES` in a real one.
pub fn image(signature: u32, games: usize) -> Vec<u8> {
    let mut disk = vec![0; games * MIB];
    let sections = [(0x0c, START, START_SIZE), (0x07, games, FIRST_END - games)];
    for (n, (kind, start, size)) in sections.into_iter().enumerate() {
        let entry = &mut disk[446 + n * 16..][..16];
        entry[4] = kind;
        entry[8..12].copy_from_slice(&((start * MIB / 512) as u32).to_le_bytes());
        entry[12..].copy_from_slice(&((size * MIB / 512) as u32).to_le_bytes());
    }
    disk[440..444].copy_from_slice(&signature.to_le_bytes());
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);

    let mut start = Cursor::new(&mut disk[START * MIB..][..START_SIZE * MIB]);
    let options = fatfs::FormatVolumeOptions::new().volume_label(*b"PI-SYSTEM  ").fat_type(fatfs::FatType::Fat32);
    fatfs::format_volume(&mut start, options.bytes_per_cluster(512)).unwrap();
    let system = fatfs::FileSystem::new(&mut start, fatfs::FsOptions::new()).unwrap();
    system.root_dir().create_file("kernel8.img").unwrap().write_all(&noise(30 * MIB)).unwrap();
    drop(system);

    let file = |name, bytes: &[u8]| Node::new(name, Content::File(bytes.to_vec()), 0).unwrap();
    let folder = |name, nodes| Node::new(name, Content::Folder(nodes), 0).unwrap();
    let nodes = [
        folder(".fseventsd", vec![file("no_log", b"")]),
        file(".metadata_never_index", b""),
        file(".booty-version", b"0.1.0\n"),
        folder("Art", Vec::new()),
        folder("Games", Vec::new()),
        file("READ ME.txt", b"Put your game files in the Games folder.\r\n"),
        booty_card::log::folder(0),
    ];
    let sectors = |mib: usize| (mib * MIB / 512) as u64;
    disk.extend(exfat::make(sectors(games), sectors(FIRST_END - games), &nodes).unwrap());
    disk
}
