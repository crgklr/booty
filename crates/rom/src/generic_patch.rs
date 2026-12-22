//! Patches that find their own place, for games without a patch file.
//! Ported from `naomi/generic_patch.py` by DragonMinded (public domain,
//! commit 7283a49).

use crate::data::RomData;
use crate::error::{Error, Result};
use crate::header::Header;

const FREE_PLAY: ([[u8; 10]; 3], [u8; 2]) = (
    [
        [0x42, 0x84, 0xEC, 0x31, 0x0C, 0x60, 0x04, 0x1E, 0x43, 0x84],
        [0x42, 0x84, 0x5C, 0x31, 0x1C, 0x7E, 0x0C, 0x60, 0x04, 0x15],
        [0x42, 0x84, 0x5C, 0x31, 0x00, 0xEB, 0x0C, 0x60, 0x04, 0x15],
    ],
    [0x1A, 0xE0],
);

const NO_ATTRACT_SOUND: ([[u8; 10]; 2], [u8; 2]) = (
    [
        [0x40, 0x63, 0x12, 0xE2, 0xEC, 0x32, 0x3C, 0x63, 0x09, 0x43],
        [0x59, 0x23, 0x31, 0x1E, 0xE3, 0x63, 0x10, 0x73, 0x40, 0x62],
    ],
    [0x00, 0xE3],
);

/// Puts `replace` over the first `search` in what the cabinet loads.
/// `None` when it is nowhere, or this is no NAOMI game.
fn patch<D: RomData>(image: &D, search: &[u8], replace: &[u8]) -> Result<Option<D>> {
    let header = Header::of(image)?;
    if !header.valid() {
        return Ok(None);
    }
    for section in header.main_executable()?.sections {
        if let Some(at) = image.find(search, section.offset.into(), section.end())? {
            let mut patched = image.clone();
            patched.overwrite(at, replace)?;
            return Ok(Some(patched));
        }
    }
    Ok(None)
}

fn patch_any<D: RomData>(image: &D, searches: &[[u8; 10]], replace: &[u8]) -> Result<D> {
    for search in searches {
        if let Some(patched) = patch(image, search, replace)? {
            return Ok(patched);
        }
    }
    Err(Error::Pattern("Could not find any pattern to patch!"))
}

/// Makes the game believe the cabinet is set to free play.
pub fn force_freeplay<D: RomData>(image: &D) -> Result<D> {
    patch_any(image, &FREE_PLAY.0, &FREE_PLAY.1)
}

/// Makes the game believe the cabinet wants silence between games.
pub fn force_no_attract_sound<D: RomData>(image: &D) -> Result<D> {
    patch_any(image, &NO_ATTRACT_SOUND.0, &NO_ATTRACT_SOUND.1)
}
