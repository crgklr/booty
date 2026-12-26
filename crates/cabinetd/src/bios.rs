//! Which BIOS chip the board has, for the log. A running game reads it for the NetDIMM, four bytes at a time.

use std::ops::Range;

/// Where the board sees its BIOS chip, past the cache.
pub(crate) const START: u32 = 0xA000_0000;
/// Read in one connection. The timer for cabinets without a key chip needs its turn in between.
pub(crate) const PIECE: u32 = 512;
const SIZE: u32 = 0x20_0000;

/// The places that tell the most, read first: the start, the line a region free BIOS has changed, and the checksum
/// Sega keeps at the end.
pub(crate) const TELLING: [(&str, Range<u32>); 3] =
    [("start", 0..0x40), ("copyright line", 0x1F_FD00..0x1F_FD40), ("end", SIZE - 0x20..SIZE)];

/// Checksums of whole chips, from MAME's list (src/mame/sega/naomi.cpp).
const KNOWN: &[(u32, &str)] = &[
    (0xD489_5685, "NAOMI epr-21576h (Japan)"),
    (0xD2A1_C6BF, "NAOMI epr-21576g (Japan)"),
    (0x08C0_ADD7, "NAOMI epr-21576e (Japan)"),
    (0x3B2A_FA7B, "NAOMI epr-21576d (Japan)"),
    (0x755A_6E07, "NAOMI epr-21576b (Japan)"),
    (0xCEDF_E439, "NAOMI epr-21576a (Japan)"),
    (0x9DAD_3495, "NAOMI epr-21576 (Japan)"),
    (0x7B45_2946, "NAOMI epr-21578h (Export)"),
    (0x5541_3214, "NAOMI epr-21578g (Export)"),
    (0x628A_27FD, "NAOMI epr-21578f (Export)"),
    (0x087F_09A3, "NAOMI epr-21578e (Export)"),
    (0xDFD5_F42A, "NAOMI epr-21578d (Export)"),
    (0x6C9A_AD83, "NAOMI epr-21578a (Export)"),
    (0xFDF1_7452, "NAOMI epr-21577h (USA)"),
    (0x25F6_4AF7, "NAOMI epr-21577g (USA)"),
    (0xCF36_E97B, "NAOMI epr-21577e (USA)"),
    (0x60DD_CBBE, "NAOMI epr-21577d (USA)"),
    (0x969D_C491, "NAOMI epr-21577a (USA)"),
    (0x3351_3691, "NAOMI epr-21579d (Korea)"),
    (0x71F9_C918, "NAOMI epr-21579 (Korea)"),
    (0xDE7C_FDB0, "NAOMI Dev BIOS v1.10"),
    (0x309A_196A, "NAOMI Dev BIOS (Nov 1998)"),
    (0x58E1_7C23, "NAOMI Development ROM Board"),
    (0xCCE0_1F1F, "NAOMI epr-21576h (multi-region hack)"),
    (0x5B28_F868, "NAOMI Dev Naomi Boot 2491"),
    (0x46DB_E90F, "NAOMI epr-21580a (Australia)"),
    (0x297E_A6ED, "NAOMI 2 epr-23605c (Japan)"),
    (0x3A32_42D4, "NAOMI 2 epr-23605b (Japan)"),
    (0x7BC3_FC2D, "NAOMI 2 epr-23605a (Japan)"),
    (0x5731_E446, "NAOMI 2 epr-23605 (Japan)"),
    (0x6EF1_DD8E, "NAOMI 2 epr-23608c (Export)"),
    (0xA554_B1E3, "NAOMI 2 epr-23608b (Export)"),
    (0xE8F8_84D1, "NAOMI 2 epr-23608a (Export)"),
    (0x929C_C3A6, "NAOMI 2 epr-23608 (Export)"),
    (0x750E_254B, "NAOMI 2 epr-23607c (USA)"),
    (0xF308_C5E9, "NAOMI 2 epr-23607b (USA)"),
    (0x2B55_ADD2, "NAOMI 2 epr-23607 (USA)"),
    (0x99E3_751F, "NAOMI 2 epr-23609b (Korea)"),
    (0xDE8E_1267, "NAOMI 2 epr-23610b (Australia)"),
    (0x353F_DBCD, "NAOMI 2 epr-23605c (multi-region hack)"),
];

/// Sega's own BIOS has its copyright here. Any other text turns on the region switches, which is how the region free
/// ones are made.
pub(crate) fn is_region_free(line: &[u8]) -> bool {
    !readable(line).starts_with("COPYRIGHT") && !readable(&swapped(line)).starts_with("COPYRIGHT")
}

/// What a whole chip is. MAME's files hold every two bytes in the order of the chip, which may not be the board's.
pub(crate) fn describe(chip: &[u8]) -> String {
    let sums = [crc32fast::hash(chip), crc32fast::hash(&swapped(chip))];
    let name = KNOWN.iter().find(|(sum, _)| sums.contains(sum)).map_or("not one MAME knows", |(_, name)| name);
    format!("{name} (checksum {:08X}, or {:08X} with its bytes swapped)", sums[0], sums[1])
}

/// Lines of text that may give a version.
pub(crate) fn texts(chip: &[u8]) -> Vec<String> {
    let is_text = |byte: &u8| byte.is_ascii_graphic() || *byte == b' ';
    let find = |chip: &[u8]| -> Vec<String> {
        let lines = chip.split(|byte| !is_text(byte)).filter(|line| line.len() >= 8);
        let lines = lines.map(|line| String::from_utf8_lossy(line).trim().to_owned());
        let telling = ["BOOT ROM", "COPYRIGHT", "NAOMIHAT", "VERSION", "MULTI"];
        let mut found: Vec<String> =
            lines.filter(|line| telling.iter().any(|word| line.to_uppercase().contains(word))).collect();
        found.dedup();
        found.truncate(20);
        found
    };
    let found = find(chip);
    if found.is_empty() { find(&swapped(chip)) } else { found }
}

/// Text as it is, anything else as a dot.
pub(crate) fn readable(data: &[u8]) -> String {
    data.iter().map(|byte| if (b' '..=b'~').contains(byte) { char::from(*byte) } else { '.' }).collect()
}

fn swapped(data: &[u8]) -> Vec<u8> {
    data.chunks(2).flat_map(|pair| pair.iter().rev().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segas_own_bios_is_told_from_a_region_free_one() {
        let line = b"COPYRIGHT (C) SEGA ENTERPRISES,LTD";
        assert!(!is_region_free(line));
        assert!(!is_region_free(&swapped(line)));
        assert!(is_region_free(&[0xFF; 64]));
    }

    #[test]
    fn versions_are_found_in_either_byte_order() {
        let mut chip = vec![0; 100];
        chip.extend(b"NAOMI BOOT ROM 2001 09/10  1.70.");
        chip.extend([0; 20]);
        assert_eq!(texts(&chip), ["NAOMI BOOT ROM 2001 09/10  1.70."]);
        assert_eq!(texts(&swapped(&chip)), ["NAOMI BOOT ROM 2001 09/10  1.70."]);
        assert!(describe(&chip).starts_with("not one MAME knows"));
    }

    #[test]
    fn no_two_known_chips_share_a_checksum() {
        let mut sums: Vec<u32> = KNOWN.iter().map(|(sum, _)| *sum).collect();
        sums.sort_unstable();
        sums.dedup();
        assert_eq!(sums.len(), KNOWN.len());
    }
}
