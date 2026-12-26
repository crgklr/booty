//! Which BIOS the board has, for the log. A running game reads it for the NetDIMM, four bytes at a time.
//!
//! Where the version is comes from the notes in MAME's src/mame/sega/naomi.cpp, and was checked in the two region free
//! ones below.

use std::ops::Range;

/// Where the board sees its BIOS chip, past the cache.
const START: u32 = 0xA000_0000;
/// "NAOMI BOOT ROM", "2002 07/08" and "1.8-", each with zeros after it.
pub(crate) const VERSION: Range<u32> = START + 0x1F_FD60..START + 0x1F_FD90;
/// The last bytes of the chip, most of them a checksum of the rest.
pub(crate) const ENDING: Range<u32> = START + 0x1F_FFF8..START + 0x20_0000;

/// BIOSes someone changed, by their ending. Nothing in the version tells them from Sega's.
const CHANGED: [([u8; 8], &str); 2] = [
    ([0x0D, 0xB9, 0x8C, 0xA4, 0xD7, 0xEF, 0xD6, 0x8F], "region free, Mathieulh's of 2020 for the NAOMI"),
    ([0x0D, 0xB9, 0xE1, 0xCD, 0xFB, 0xFB, 0x3E, 0x28], "region free, Mathieulh's of 2020 for the NAOMI 2"),
];

/// The letter on the label of Sega's chip, for the NAOMI and the NAOMI 2.
const LETTERS: [(&str, &str, &str); 8] = [
    ("1.10", "A", ""),
    ("1.20", "B", ""),
    ("1.30", "C", ""),
    ("1.40", "D", ""),
    ("1.50", "E", "with no letter"),
    ("1.60", "F", "A"),
    ("1.70", "G", "B"),
    ("1.8", "H", "C"),
];

pub(crate) fn describe(version: &[u8], ending: &[u8], is_naomi_2: bool) -> String {
    let is_text = |byte: &u8| byte.is_ascii_graphic() || *byte == b' ';
    let words = version.split(|byte| !is_text(byte)).filter(|word| !word.is_empty());
    let text = words.map(|word| String::from_utf8_lossy(word).trim().to_owned()).collect::<Vec<_>>().join(" ");
    let number = text.rsplit(' ').next().unwrap_or_default();
    let letter = LETTERS.iter().find(|(known, ..)| text.contains("BOOT ROM") && number.starts_with(known));
    let letter = letter.map(|(_, naomi, naomi_2)| if is_naomi_2 { *naomi_2 } else { *naomi });
    let letter =
        letter.filter(|letter| !letter.is_empty()).map_or(String::new(), |letter| format!(", revision {letter}"));
    let changed = CHANGED.iter().find(|(known, _)| known == ending);
    let changed = changed.map_or(String::new(), |(_, name)| format!(", {name}"));
    format!("{text:?}{letter}{changed} (ends in {ending:02X?})")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: &[u8] = b"NAOMI BOOT ROM\0\x002002 07/08\0\x001.8-\0\0\0\0";

    #[test]
    fn a_region_free_bios_is_named() {
        let (ending, _) = CHANGED[0];
        let name = describe(LATEST, &ending, false);
        assert!(name.starts_with(
            r#""NAOMI BOOT ROM 2002 07/08 1.8-", revision H, region free, Mathieulh's of 2020 for the NAOMI (ends"#
        ));
    }

    #[test]
    fn the_same_version_has_another_letter_on_a_naomi_2() {
        assert!(describe(LATEST, &[0; 8], true).starts_with(r#""NAOMI BOOT ROM 2002 07/08 1.8-", revision C (ends"#));
    }

    #[test]
    fn an_unknown_one_claims_nothing() {
        assert_eq!(describe(&[0; 48], &[1, 2], false), r#""" (ends in [01, 02])"#);
        assert_eq!(describe(b"HELLO 1.70", &[], false), r#""HELLO 1.70" (ends in [])"#);
    }

    /// `BOOTY_BIOS_FILES`: the two real files, first the NAOMI's.
    #[test]
    #[ignore = "needs BIOS files, which are not ours to share"]
    fn the_real_ones_are_named() {
        let files = std::env::var("BOOTY_BIOS_FILES").unwrap();
        for (file, is_naomi_2) in files.split(':').zip([false, true]) {
            let chip = std::fs::read(file).unwrap();
            let part = |range: Range<u32>| &chip[(range.start - START) as usize..(range.end - START) as usize];
            let name = describe(part(VERSION), part(ENDING), is_naomi_2);
            println!("{name}");
            assert!(name.contains("region free") && name.contains("revision"));
        }
    }
}
