//! What the app writes, looked at with the Pi's own eyes.

use super::*;
use crate::write::{self, Disk, Image};
use sha2::Digest;
use std::io::{Read, Seek, SeekFrom, Write};

#[path = "../../tests/image/mod.rs"]
mod image;

const MIB: usize = 1 << 20;

/// A drive of any size, of which only what is not zero takes memory.
struct Sparse {
    blocks: BTreeMap<u64, Vec<u8>>,
    size: u64,
    at: u64,
    writes: usize,
}

const BLOCK: usize = 4096;

impl Sparse {
    fn new(size: u64) -> Self {
        Self { blocks: BTreeMap::new(), size: size / BLOCK as u64 * BLOCK as u64, at: 0, writes: 0 }
    }
}

impl Read for Sparse {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        assert!(self.at + bytes.len() as u64 <= self.size);
        for part in bytes.chunks_mut(BLOCK) {
            match self.blocks.get(&(self.at / BLOCK as u64)) {
                Some(block) => part.copy_from_slice(block),
                None => part.fill(0),
            }
            self.at += BLOCK as u64;
        }
        Ok(bytes.len())
    }
}

impl Write for Sparse {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert!(self.at + bytes.len() as u64 <= self.size);
        for part in bytes.chunks(BLOCK) {
            let n = self.at / BLOCK as u64;
            if part.iter().all(|&b| b == 0) {
                self.blocks.remove(&n)
            } else {
                self.blocks.insert(n, part.to_vec())
            };
            self.at += BLOCK as u64;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Sparse {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let SeekFrom::Start(at) = to else { panic!("{to:?}") };
        self.at = at;
        Ok(at)
    }
}

impl Disk for Sparse {
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// As the Pi sees it.
impl Card for Sparse {
    fn sectors(&mut self) -> io::Result<u64> {
        Ok(self.size / SECTOR)
    }

    fn read(&mut self, at: u64) -> io::Result<Sector> {
        let (mut sector, within) = ([0; SECTOR as usize], (at * SECTOR) as usize % BLOCK);
        if let Some(block) = self.blocks.get(&(at * SECTOR / BLOCK as u64)) {
            sector.copy_from_slice(&block[within..][..SECTOR as usize]);
        }
        Ok(sector)
    }

    fn write(&mut self, _: u64, _: &Sector) -> io::Result<()> {
        self.writes += 1;
        Ok(())
    }
}

fn kept(image: &[u8]) -> Kept {
    let mut kept = Kept::default();
    for (n, piece) in image.chunks(MIB).enumerate() {
        kept.look((n * MIB) as u64, piece);
    }
    kept
}

#[test]
fn the_pi_finds_nothing_to_do_on_any_size() {
    let image = image::image(image::BOOTY, false);
    let sha256 = Sha256(sha2::Sha256::digest(&image).into());
    let least = (image::FIRST_END * MIB) as u64;
    for size in [least, 15_600_000_000, 31_900_000_000, 63_800_000_000, 512_000_000_000, 1_000_000_000_000] {
        let mut disk = Sparse::new(size);
        let changes = kept(&image).grow(size).unwrap();
        let whole = Image { from: &mut &image[..], size: image.len() as u64, sha256, changes: &changes };
        assert!(write::write(&mut disk, size, whole, &mut |_, _, _| Ok(())).is_ok());

        let pi = booty_card::grow(&mut disk, image::BOOTY).unwrap();
        assert_eq!((pi.grown, pi.state, disk.writes), (false, State::Clean, 0), "{size}");
        let end = (pi.start + pi.sectors) * SECTOR;
        // Its file table is for 512 GB, in the units computers count in.
        let most = (512 << 30) + (200 * MIB) as u64;
        assert!(end <= size && (size - end < 4 * MIB as u64 || end > 512 << 30 && end < most), "{size} {end}");
    }
}

#[test]
fn a_drive_that_ends_before_booty_games_does_is_too_small() {
    let need = (image::FIRST_END * MIB) as u64;
    let image = image::image(image::BOOTY, false);
    for have in [7_900_000_000, need - 1] {
        assert_eq!(kept(&image).grow(have), Err(Problem::TooSmall { need, have }));
    }
    assert_eq!(kept(&image).grow(need), Ok(Vec::new()));
}

#[test]
fn an_image_that_is_not_bootys_is_refused() {
    let good = image::image(image::BOOTY, false);
    let mut no_games = good.clone();
    no_games[image::GAMES * MIB + 82] = 0;
    for bad in [&[][..], &[0; 700], &vec![0; 90 * MIB], &good[..5 * MIB], &no_games] {
        assert_eq!(kept(bad).grow(64_000_000_000), Err(Problem::FileDamaged));
    }
}

#[test]
fn changes_go_where_they_belong() {
    let changes = [Change { at: 6, bytes: vec![1, 2] }, Change { at: u64::MAX, bytes: vec![9] }];
    let mut piece = [0; 4];
    apply(&changes, 0, &mut piece);
    apply(&changes, 8, &mut piece);
    assert_eq!(piece, [0; 4]);
    apply(&changes, 4, &mut piece);
    assert_eq!(piece, [0, 0, 1, 2]);
}
