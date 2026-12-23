use super::*;
use std::io::Write;

#[path = "../../tests/image/mod.rs"]
mod image;

const MIB: usize = 1 << 20;
const GAMES: usize = image::GAMES * MIB;

fn fit(image: &[u8], drive: u64) -> Result<Fitted, Problem> {
    let mut fitting = Fitting::new(*image.first_chunk().ok_or(Problem::FileDamaged)?, drive)?;
    for (n, piece) in image.chunks(MIB).enumerate() {
        fitting.look((n * MIB) as u64, piece)?;
    }
    fitting.finish()
}

/// The table's entry for BOOTY GAMES, as start and length in sectors.
fn entry(table: &[u8]) -> (u64, u64) {
    let number = |at: usize| u64::from(u32::from_le_bytes(table[at..at + 4].try_into().unwrap()));
    (number(470), number(474))
}

#[test]
fn it_fills_a_drive_of_any_size_with_the_same_files() {
    let image = image::image(image::BOOTY, image::GAMES);
    let least = (image::FIRST_END * MIB) as u64;
    for drive in [least, 15_600_000_000, 63_800_000_000, 512_000_000_000, 2_000_000_000_000] {
        let fitted = fit(&image, drive).unwrap();
        assert!(fitted.table[..474] == image[..474] && fitted.table[478..] == image[478..512]);
        let (start, sectors) = entry(&fitted.table);
        let end = (start + sectors) * SECTOR;
        assert!(end <= drive && drive - end < 4 * MIB as u64, "{drive}");
        assert_eq!(fitted.games[72..80], sectors.to_le_bytes());
        // The same files: laid out for the image again, they are the image.
        let mut made = Section { start, bytes: &fitted.games };
        let nodes = ExFat::read(&mut made, start).unwrap().unwrap().nodes(&mut made).unwrap();
        assert!(exfat::make(start, entry(&image).1, &nodes).unwrap() == image[GAMES..]);
    }
}

#[test]
fn what_is_written_is_the_image_but_for_the_table_and_booty_games() {
    let image = image::image(image::BOOTY, image::GAMES);
    let path = std::env::temp_dir().join(format!("booty-fit-{}.xz", std::process::id()));
    let mut xz = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(0)).unwrap();
    xz.write_all(&image).unwrap();
    std::fs::write(&path, xz.finish().unwrap()).unwrap();
    let fitted = fit(&image, 256_000_000_000).unwrap();
    let mut whole = Vec::new();
    fitted.open(&path).unwrap().read_to_end(&mut whole).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!((whole.len() as u64, Sha256(sha2::Sha256::digest(&whole).into())), (fitted.size, fitted.sha256));
    assert!(whole[..512] == fitted.table && whole[512..GAMES] == image[512..GAMES] && whole[GAMES..] == fitted.games);
}

#[test]
fn a_drive_that_ends_before_booty_games_does_is_too_small() {
    let need = (image::FIRST_END * MIB) as u64;
    let image = image::image(image::BOOTY, image::GAMES);
    for have in [0, 7_900_000_000, need - 1] {
        assert_eq!(fit(&image, have).err(), Some(Problem::TooSmall { need, have }));
    }
}

#[test]
fn an_image_that_is_not_bootys_is_refused() {
    let good = image::image(image::BOOTY, image::GAMES);
    let mut no_games = good.clone();
    no_games[GAMES + 3] = 0;
    for bad in [&[][..], &[0; 700], &good[..5 * MIB], &good[..good.len() - MIB], &no_games] {
        assert_eq!(fit(bad, 64_000_000_000).err(), Some(Problem::FileDamaged));
    }
}
