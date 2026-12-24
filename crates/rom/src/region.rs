//! Games that can run as another region than the cabinet's.
//!
//! These games ask the board for its region once, through one small function of Sega's library. It hands out the
//! address of what the board said, and the region is the first word there. The new function writes the region we want
//! into that word first. The program and its test menu each have a copy.

use std::io::{self, Read, Seek, SeekFrom};

use crate::header::Region;
use crate::prepare::Patch;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Known {
    serial: &'static [u8; 4],
    size: u64,
    /// Where the function is in the file.
    at: [u64; 2],
    /// The one most people want, whatever the cabinet is.
    usual: Region,
}

const KNOWN: [Known; 2] = [
    // Marvel vs. Capcom 2
    Known { serial: b"BBG0", size: 143_242_752, at: [0x1D8390, 0x3CC020], usual: Region::Usa },
    // Capcom vs. SNK 2
    Known { serial: b"BDV0", size: 159_383_552, at: [0x116450, 0x20BAD0], usual: Region::Japan },
];

/// mov.l address,r0; rts; nop; and nothing up to the next function.
const OLD: [u8; 10] = [0x11, 0xD0, 0x0B, 0x00, 0x09, 0x00, 0x09, 0x00, 0x09, 0x00];

/// mov.l address,r0; mov #region,r1; mov.l r1,@r0; rts; nop
fn new(region: Region) -> [u8; 10] {
    [0x11, 0xD0, place(region) as u8, 0xE1, 0x12, 0x20, 0x0B, 0x00, 0x09, 0x00]
}

/// As the board numbers them.
fn place(region: Region) -> usize {
    region as usize
}

pub(crate) const NAMES: [(Region, &str); 5] = [
    (Region::Japan, "Japan"),
    (Region::Usa, "USA"),
    (Region::Export, "Export"),
    (Region::Korea, "Korea"),
    (Region::Australia, "Australia"),
];

pub(crate) fn name(region: Region) -> &'static str {
    NAMES[place(region)].1
}

pub(crate) fn known(serial: [u8; 4], size: u64) -> Option<&'static Known> {
    KNOWN.iter().find(|game| *game.serial == serial && game.size == size)
}

impl Known {
    /// Another version of a game can have the same size and keep its function elsewhere.
    pub(crate) fn fits(&self, file: &mut (impl Read + Seek)) -> io::Result<bool> {
        for at in self.at {
            let mut there = Vec::new();
            file.seek(SeekFrom::Start(at))?;
            file.take(OLD.len() as u64).read_to_end(&mut there)?;
            if there != OLD {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The owner's choice, or what is usual for this game.
    pub(crate) fn region(&self, chosen: Option<&String>) -> Region {
        let chosen = chosen.and_then(|chosen| NAMES.iter().find(|(_, name)| name == chosen));
        chosen.map_or(self.usual, |(region, _)| *region)
    }

    pub(crate) fn usual(&self) -> Region {
        self.usual
    }

    pub(crate) fn patch(&self, region: Region) -> Patch {
        let hex = |bytes: [u8; 10]| bytes.map(|byte| format!("{byte:02X}")).join(" ");
        let lines = self.at.map(|at| format!("{at:X}: {} -> {}", hex(OLD), hex(new(region))));
        Patch::new(format!("runs as {}", name(region)), &lines.join("\n"))
    }
}
