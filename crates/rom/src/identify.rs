//! What a game file says about itself. Which game that makes it is for the
//! `library` crate to decide: titles can be missing, shared or misleading, and
//! so can serials (`ABC0` is a placeholder many unrelated games kept).

use std::io::{self, Read, Seek, SeekFrom};

use sha1::{Digest, Sha1};

use crate::header::{Date, Header, Region, Version};
use crate::region;
use crate::text;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The length of the file in bytes.
    pub size: u64,
    /// The label at the start, if the cabinet would accept this file at all.
    pub naomi: Option<NaomiLabel>,
    /// The label an Atomiswave game keeps from before it was converted. It is
    /// the better one: a conversion's NAOMI title is often only "AWNAOMI".
    pub atomiswave: Option<AtomiswaveLabel>,
    /// How to make it run as another region, for the games where that is known.
    pub(crate) region: Option<&'static region::Known>,
}

/// Fields that hold something unreadable are left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NaomiLabel {
    pub version: Version,
    pub serial: [u8; 4],
    pub maker: Option<String>,
    /// The title for each of the eight regions there is room for, in file
    /// order. The source names the first five; games fill in the others too.
    pub titles: [String; TITLES],
    pub date: Option<Date>,
    /// The regions of cabinet this runs on. Empty when unreadable, as are the next two.
    pub regions: Vec<Region>,
    pub players: Vec<u8>,
    /// "horizontal", "vertical" or both.
    pub orientations: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomiswaveLabel {
    pub maker: Option<String>,
    pub title: Option<String>,
    pub date: Option<Date>,
}

const TITLES: usize = 8;
const TITLES_AT: usize = 0x30;
const TITLE_LENGTH: usize = 0x20;
const ATOMISWAVE_AT: u64 = 0xFF00;
const ATOMISWAVE_MAGIC: &[u8] = b"SYSTEM_X_APP";
const ATOMISWAVE_LENGTH: usize = 0x58;

/// Reads the labels in a game file.
pub fn identify(file: &mut (impl Read + Seek)) -> io::Result<Identity> {
    let size = file.seek(SeekFrom::End(0))?;
    let start = read_at(file, 0, Header::LENGTH)?;
    let old = read_at(file, ATOMISWAVE_AT, ATOMISWAVE_LENGTH)?;
    let naomi = naomi(&Header::new(&start));
    let region = match naomi.as_ref().and_then(|label| region::known(label.serial, size)) {
        Some(game) if game.fits(file)? => Some(game),
        _ => None,
    };
    Ok(Identity { size, naomi, atomiswave: atomiswave(&old), region })
}

/// The SHA-1 of the whole file, for telling apart versions that share a title.
pub fn sha1(file: &mut (impl Read + Seek)) -> io::Result<[u8; 20]> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha1::new();
    let mut piece = vec![0; 1 << 16];
    loop {
        match file.read(&mut piece) {
            Ok(0) => return Ok(hash.finalize().into()),
            Ok(count) => hash.update(&piece[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Up to `length` bytes, fewer when the file ends first.
fn read_at(file: &mut (impl Read + Seek), at: u64, length: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut out = Vec::with_capacity(length);
    file.take(length as u64).read_to_end(&mut out)?;
    Ok(out)
}

fn naomi(header: &Header) -> Option<NaomiLabel> {
    Some(NaomiLabel {
        version: header.version().ok()?,
        serial: header.serial().ok()?,
        maker: header.publisher().ok().filter(|maker| !maker.is_empty()),
        titles: std::array::from_fn(|region| {
            let title = &header.data()[TITLES_AT + region * TITLE_LENGTH..][..TITLE_LENGTH];
            // A few odd letters must not hide a title that is otherwise known.
            String::from_utf8_lossy(title).trim_matches([' ', '\0']).to_owned()
        }),
        date: header.date().ok(),
        regions: header.regions().unwrap_or_default(),
        players: header.players().unwrap_or_default(),
        orientations: header.orientations().unwrap_or_default(),
    })
}

fn atomiswave(label: &[u8]) -> Option<AtomiswaveLabel> {
    if label.len() < ATOMISWAVE_LENGTH || !label.starts_with(ATOMISWAVE_MAGIC) {
        return None;
    }
    let words = |from: usize, to: usize| {
        let field = &label[from..to];
        let words = std::str::from_utf8(field).ok().filter(|words| words.is_ascii())?;
        let words = text::strip(words.trim_matches('\0'));
        (!words.is_empty()).then(|| words.to_owned())
    };
    let date = words(0x50, 0x58)
        .filter(|date| date.len() == 8)
        .and_then(|date| Date::new(date[..4].parse().ok()?, date[4..6].parse().ok()?, date[6..].parse().ok()?).ok());
    Some(AtomiswaveLabel { maker: words(0x10, 0x30), title: words(0x30, 0x50), date })
}
