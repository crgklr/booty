//! Games that can run as another region than the cabinet's.
//!
//! Sega's library keeps what the board said about itself, and the region is the first word there. The games look at that
//! word through one small function that hands out its address, so the new function writes the region we want first. But
//! the library also asks the board again while the game starts, and fills the word in anew from one of two places. There
//! it gets the region we want as well. The program and its test menu each have a copy of all three.

use std::io::{self, Read, Seek, SeekFrom};

use crate::header::Region;
use crate::prepare::Patch;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Known {
    serial: &'static [u8; 4],
    size: u64,
    /// Where the function is in the file. The other two places are always as far behind it.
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
const OLD: &[u8] = &[0x11, 0xD0, 0x0B, 0x00, 0x09, 0x00, 0x09, 0x00, 0x09, 0x00];

/// What is there, how far behind the function, and what takes its place.
fn changes(region: Region) -> [(u64, &'static [u8], Vec<u8>); 3] {
    let region = place(region) as u8;
    [
        // mov.l address,r0; mov #region,r1; mov.l r1,@r0; rts; nop
        (0, OLD, vec![0x11, 0xD0, region, 0xE1, 0x12, 0x20, 0x0B, 0x00, 0x09, 0x00]),
        // The region goes to the function that fills the word in, in r6: mov r12,r6 and mov r11,r6; now mov #region,r6
        (0x3D4, &[0xC3, 0x66], vec![region, 0xE6]),
        (0x564, &[0xB3, 0x66], vec![region, 0xE6]),
    ]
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
    fn places(&self, region: Region) -> impl Iterator<Item = (u64, &'static [u8], Vec<u8>)> {
        self.at.into_iter().flat_map(move |at| changes(region).map(|(behind, old, new)| (at + behind, old, new)))
    }

    /// Another version of a game can have the same size and keep its function elsewhere.
    pub(crate) fn fits(&self, file: &mut (impl Read + Seek)) -> io::Result<bool> {
        for (at, old, _) in self.places(self.usual) {
            let mut there = Vec::new();
            file.seek(SeekFrom::Start(at))?;
            file.take(old.len() as u64).read_to_end(&mut there)?;
            if there != old {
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
        let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ");
        let lines = self.places(region).map(|(at, old, new)| format!("{at:X}: {} -> {}", hex(old), hex(&new)));
        Patch::new(format!("runs as {}", name(region)), &lines.collect::<Vec<_>>().join("\n"))
    }
}
