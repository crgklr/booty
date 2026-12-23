//! For finding out what macOS does with BOOTY GAMES of different sizes. Makes the drives as files, grown by the Pi's
//! own code; `tests/drives/mac-look.sh` shows them to the system.
#![cfg(unix)]

use booty_card::{Card, grow};
use std::{
    env,
    fs::{self, File},
    os::unix::fs::FileExt,
    path::PathBuf,
};

mod image;

const MIB: usize = 1 << 20;

fn lay(name: &str, size_mb: u64, image: &[u8], dirty: bool) {
    let path = PathBuf::from(env::var_os("BOOTY_LOOK").unwrap()).join(format!("{name}.img"));
    let mut disk = File::options().read(true).write(true).create_new(true).open(path).unwrap();
    disk.set_len(size_mb * MIB as u64).unwrap();
    for (n, piece) in image.chunks(MIB).enumerate().filter(|(_, piece)| piece.iter().any(|&b| b != 0)) {
        disk.write_all_at(piece, (n * MIB) as u64).unwrap();
    }
    let now = grow(&mut disk, image::BOOTY).unwrap();
    if dirty {
        let first = disk.read(now.start).unwrap();
        let table = now.start + u64::from(u16::from_le_bytes([first[14], first[15]]));
        let mut marks = disk.read(table).unwrap();
        marks[7] &= !0x0c;
        disk.write(table, &marks).unwrap();
    }
    println!("{name}: {now:?}");
}

#[test]
#[ignore = "makes large files in BOOTY_LOOK"]
fn lay_out() {
    let (near, far) = (image::image(image::BOOTY, false), image::image(image::BOOTY, true));
    for size in [14_000, 30_000, 60_000, 128_000, 512_000] {
        lay(&format!("near-{size}"), size, &near, false);
    }
    for size in [14_000, 60_000] {
        lay(&format!("far-{size}"), size, &far, false);
        lay(&format!("dirty-{size}"), size, &near, true);
    }
    // BOOTY GAMES as card/image/make-shared.sh makes it, without its empty end.
    if let Some(shared) = env::var_os("BOOTY_SHARED") {
        let shared = fs::read(shared).unwrap();
        const START: usize = 1284;
        let mut whole = near[..512].to_vec();
        whole.resize(START * MIB, 0);
        whole.extend(shared);
        whole[470..474].copy_from_slice(&((START * MIB / 512) as u32).to_le_bytes());
        whole[474..478].copy_from_slice(&(((image::FIRST_END - START) * MIB / 512) as u32).to_le_bytes());
        // PI-SYSTEM is not here.
        whole[446..462].fill(0);
        for size in [14_000, 60_000] {
            lay(&format!("real-{size}"), size, &whole, false);
        }
    }
}
