//! A minimal reader of inside titles, standing in until `crates/rom` is joined at [`ReadInside`]. It judges no file damaged beyond being too short to hold a header.

use crate::reader::{Damage, Inside, ReadInside, ReadProblem};
use booty_proto::System;
use std::{
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::Path,
};

const HEADER: usize = 0x138;
/// One title of 32 letters for each of eight regions.
const TITLES: std::ops::Range<usize> = 0x30..0x130;
const TITLE: usize = 32;
const SERIAL: std::ops::Range<usize> = 0x134..0x138;
/// Where Atomiswave conversions keep the original game's label.
const ORIGINAL: u64 = 0xFF00;

pub struct PlainReader;

impl ReadInside for PlainReader {
    fn read(&self, path: &Path) -> Result<Inside, ReadProblem> {
        let mut file = File::open(path)?;
        let front = header(&mut file, 0)?.ok_or(Damage::CutShort)?;
        let system = if front.starts_with(b"NAOMI") {
            Some(System::Naomi)
        } else if front.starts_with(b"Naomi2") {
            Some(System::Naomi2)
        } else {
            None
        };
        let mut inside = Inside { system, ..Inside::default() };
        if inside.system.is_some() {
            inside.titles = front[TITLES].chunks(TITLE).map(text).filter(|t| !t.is_empty()).collect();
            inside.titles.dedup();
            inside.serial = Some(text(&front[SERIAL])).filter(|s| !s.is_empty());
        }
        if let Some(original) = header(&mut file, ORIGINAL)?.filter(|h| h.starts_with(b"SYSTEM_X_APP")) {
            inside.system = Some(System::Atomiswave);
            inside.titles.push(text(&original[TITLES][..TITLE]));
        }
        Ok(inside)
    }
}

/// `None` when the file ends before the header does.
fn header(file: &mut File, at: u64) -> std::io::Result<Option<[u8; HEADER]>> {
    let mut bytes = [0; HEADER];
    file.seek(SeekFrom::Start(at))?;
    match file.read_exact(&mut bytes) {
        Ok(()) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim_matches([' ', '\0']).to_string()
}
