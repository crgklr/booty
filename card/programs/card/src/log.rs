//! `Logs/Booty log.txt` on BOOTY GAMES, which any computer can open. The file is there from the beginning at its full
//! size. The Pi never opens the drive for writing: it replaces the bytes inside this file, where they are on the SD card.

use crate::{
    Card, Error, SECTOR,
    exfat::{Content, ExFat, Node},
    sections,
};
use std::ops::Range;

const FOLDER: &str = "Logs";
const NAME: &str = "Booty log.txt";
/// Enough for a test's log, which is up to 4 MiB, and what came before it.
pub const SIZE: u64 = 8 << 20;
/// The first sector. It is never written again, so it always tells whether the file is really this one.
const TITLE: &str = "What Booty did, the newest start first. Booty writes over this file: copy it to keep it.\r\n";
/// What is left over is lines of this many spaces: one endless line makes some programs slow.
const LINE: usize = 128;

/// What the image has for it.
pub fn folder(time: u32) -> Node {
    let file = Node::new(NAME, Content::File(page(b"", SIZE)), time);
    let own = file.and_then(|file| Node::new(FOLDER, Content::Folder(vec![file]), time));
    own.expect("both names are short")
}

/// The whole file with this text in it: `length` bytes, whatever the text's length is.
pub fn page(text: &[u8], length: u64) -> Vec<u8> {
    let mut page = TITLE.as_bytes().to_vec();
    page.resize(SECTOR as usize - 2, b' ');
    page.extend(b"\r\n");
    page.extend(text);
    let used = page.len();
    page.resize(length as usize, b' ');
    page.iter_mut().skip(used).step_by(LINE).for_each(|end| *end = b'\n');
    page
}

/// Where the file's bytes are on the card. `None` if it is not there, is another file by that name, or the drive is
/// marked: until it is repaired, two files may claim the same place.
pub fn places(card: &mut impl Card, signature: u32) -> Result<Option<Vec<Range<u64>>>, Error> {
    let (_, start, _) = sections(card, signature)?;
    let Some(exfat) = ExFat::read(card, start)?.filter(|exfat| !exfat.dirty) else { return Ok(None) };
    let Some(places) = exfat.place(card, &[FOLDER, NAME])? else { return Ok(None) };
    let Some(first) = places.first().filter(|first| first.end - first.start >= SECTOR) else { return Ok(None) };
    Ok((card.read(first.start / SECTOR)?[..] == page(b"", SECTOR)).then_some(places))
}
