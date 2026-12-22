//! The NAOMI header at the start of every game file.
//! Ported from `naomi/rom.py` by DragonMinded (public domain, commit 7283a49).

use std::collections::BTreeMap;
use std::fmt;

use crate::data::RomData;
use crate::error::{Error, Result};
use crate::text;

/// Which language and rules a cabinet's BIOS asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Region {
    Japan = 0,
    Usa = 1,
    Export = 2,
    Korea = 3,
    Australia = 4,
}

impl Region {
    pub const ALL: [Region; 5] = [Region::Japan, Region::Usa, Region::Export, Region::Korea, Region::Australia];

    /// The source's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Region::Japan => "REGION_JAPAN",
            Region::Usa => "REGION_USA",
            Region::Export => "REGION_EXPORT",
            Region::Korea => "REGION_KOREA",
            Region::Australia => "REGION_AUSTRALIA",
        }
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NaomiRomRegionEnum.{}", self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Naomi1 = 1,
    Naomi2 = 2,
}

impl Version {
    pub const ALL: [Version; 2] = [Version::Naomi1, Version::Naomi2];

    /// The source's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Version::Naomi1 => "VERSION_NAOMI_1",
            Version::Naomi2 => "VERSION_NAOMI_2",
        }
    }

    fn magic(self) -> &'static [u8; 16] {
        match self {
            Version::Naomi1 => b"NAOMI           ",
            Version::Naomi2 => b"Naomi2          ",
        }
    }
}

/// A piece of the file the cabinet copies into memory before the game runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub offset: u32,
    pub length: u32,
    pub load_address: u32,
}

impl Section {
    /// Where in the file the piece ends.
    pub(crate) fn end(&self) -> i64 {
        i64::from(self.offset) + i64::from(self.length)
    }
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "NaomiRomSection(offset={}, length={}, load_address={:#x})",
            self.offset, self.length, self.load_address
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executable {
    pub entrypoint: u32,
    pub sections: Vec<Section>,
}

impl fmt::Display for Executable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sections: Vec<String> = self.sections.iter().map(Section::to_string).collect();
        write!(f, "NaomiExecutable(entrypoint={:#x}, sections=[{}])", self.entrypoint, sections.join(", "))
    }
}

/// The system settings a game asks for when the cabinet has none saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EepromDefaults {
    pub region: Region,
    pub apply_settings: bool,
    pub force_vertical: bool,
    pub force_silent: bool,
    /// `individual` or `common`.
    pub chute: String,
    pub coin_setting: u8,
    pub coin_1_rate: u8,
    pub coin_2_rate: u8,
    pub credit_rate: u8,
    pub bonus: u8,
    pub sequences: Vec<String>,
}

impl fmt::Display for EepromDefaults {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let truth = |truth| if truth { "True" } else { "False" };
        let sequences: Vec<String> = self.sequences.iter().map(|s| text::quoted(s)).collect();
        write!(
            f,
            "NaomiEEPROMDefaults(region=<{}: {}>, apply_settings={}, force_vertical={}, \
             force_silent={}, chute={}, coin_setting={}, coin_1_rate={}, coin_2_rate={}, \
             credit_rate={}, bonus={}, sequences=[{}])",
            self.region,
            self.region as u8,
            truth(self.apply_settings),
            truth(self.force_vertical),
            truth(self.force_silent),
            text::quoted(&self.chute),
            self.coin_setting,
            self.coin_1_rate,
            self.coin_2_rate,
            self.credit_rate,
            self.bonus,
            sequences.join(", ")
        )
    }
}

/// A day that exists, in the years 1 to 9999.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self> {
        let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => 0,
        };
        if !(1..=9999).contains(&year) || day == 0 || day > days {
            return Err(Error::Date);
        }
        Ok(Date { year, month, day })
    }

    pub fn year(self) -> u16 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

const NAMES: usize = 0x30;
const TEXT: usize = 0x20;
const DEFAULTS: usize = 0x1E0;
const SEQUENCES: usize = 0x260;
const MAIN: usize = 0x360;
const TEST: usize = 0x3C0;
const MAIN_ENTRY: usize = 0x420;
const TEST_ENTRY: usize = 0x424;
const MAX_SECTIONS: usize = 8;

/// The first 0x500 bytes of a game. Shorter files are filled out with zeros.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    data: [u8; Header::LENGTH],
}

impl Default for Header {
    fn default() -> Self {
        let mut data = [0; Header::LENGTH];
        data[..16].copy_from_slice(Version::Naomi1.magic());
        data[0x4FF] = 0xFF;
        Header { data }
    }
}

impl Header {
    pub const LENGTH: usize = 0x500;

    pub fn new(start: &[u8]) -> Self {
        let mut data = [0; Header::LENGTH];
        let length = start.len().min(Header::LENGTH);
        data[..length].copy_from_slice(&start[..length]);
        Header { data }
    }

    pub fn of(image: &impl RomData) -> Result<Self> {
        Ok(Header::new(&image.part(0, Header::LENGTH as i64)?))
    }

    pub fn data(&self) -> &[u8; Header::LENGTH] {
        &self.data
    }

    fn magic(&self) -> Option<Version> {
        Version::ALL.into_iter().find(|version| self.data.starts_with(version.magic()))
    }

    /// Whether this is a NAOMI header, and not an encrypted one.
    pub fn valid(&self) -> bool {
        self.magic().is_some() && self.data[0x4FF] == 0xFF
    }

    fn check(&self) -> Result<()> {
        if self.valid() { Ok(()) } else { Err(Error::rom("Not a valid Naomi ROM!")) }
    }

    fn put_text(&mut self, at: usize, text: &str) -> Result<()> {
        if !text.is_ascii() {
            return Err(Error::Encoding("ASCII"));
        }
        let length = text.len().min(TEXT);
        self.data[at..at + TEXT].fill(b' ');
        self.data[at..at + length].copy_from_slice(&text.as_bytes()[..length]);
        Ok(())
    }

    fn text(&self, at: usize) -> Result<String> {
        let bytes = &self.data[at..at + TEXT];
        if !bytes.is_ascii() {
            return Err(Error::Encoding("ASCII"));
        }
        let text: String = bytes.iter().map(|&byte| if byte == 0 { ' ' } else { char::from(byte) }).collect();
        Ok(text::strip(&text).to_owned())
    }

    fn u32(&self, at: usize) -> u32 {
        let d = &self.data;
        u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    }

    fn put_u32(&mut self, at: usize, value: u32) {
        self.data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn version(&self) -> Result<Version> {
        self.check()?;
        self.magic().ok_or_else(|| Error::logic("Logic error!"))
    }

    pub fn set_version(&mut self, version: Version) -> Result<()> {
        self.check()?;
        self.data[..16].copy_from_slice(version.magic());
        Ok(())
    }

    pub fn publisher(&self) -> Result<String> {
        self.check()?;
        self.text(0x10)
    }

    pub fn set_publisher(&mut self, publisher: &str) -> Result<()> {
        self.check()?;
        self.put_text(0x10, publisher)
    }

    /// The game's title in each region.
    pub fn names(&self) -> Result<BTreeMap<Region, String>> {
        Region::ALL.into_iter().map(|region| Ok((region, self.name(region)?))).collect()
    }

    pub fn name(&self, region: Region) -> Result<String> {
        self.check()?;
        self.text(NAMES + TEXT * region as usize)
    }

    /// Writes a title for every region. The header has room for three more
    /// regions that no cabinet uses; those are left blank.
    pub fn set_names(&mut self, names: &BTreeMap<Region, String>) -> Result<()> {
        self.check()?;
        for region in Region::ALL {
            let name = names.get(&region).ok_or(Error::MissingName(region))?;
            self.put_text(NAMES + TEXT * region as usize, name)?;
        }
        for unused in Region::ALL.len()..8 {
            self.put_text(NAMES + TEXT * unused, "")?;
        }
        Ok(())
    }

    pub fn sequence_texts(&self) -> Result<Vec<String>> {
        self.check()?;
        (0..8).map(|i| self.text(SEQUENCES + TEXT * i)).collect()
    }

    /// Writes up to eight texts and blanks the rest.
    pub fn set_sequence_texts(&mut self, texts: &[String]) -> Result<()> {
        self.check()?;
        if texts.len() > 8 {
            return Err(Error::rom("Expected list of eight strings for sequence texts!"));
        }
        for i in 0..8 {
            self.put_text(SEQUENCES + TEXT * i, texts.get(i).map_or("", String::as_str))?;
        }
        Ok(())
    }

    pub fn defaults(&self) -> Result<BTreeMap<Region, EepromDefaults>> {
        self.check()?;
        let texts = self.sequence_texts()?;
        Ok(Region::ALL
            .into_iter()
            .map(|region| {
                let at = DEFAULTS + 0x10 * region as usize;
                let raw = &self.data[at..at + 0x10];
                let defaults = EepromDefaults {
                    region,
                    apply_settings: raw[0] == 1,
                    force_vertical: raw[1] & 1 != 0,
                    force_silent: raw[1] & 2 != 0,
                    chute: if raw[2] != 0 { "individual" } else { "common" }.to_owned(),
                    coin_setting: raw[3],
                    coin_1_rate: raw[4],
                    coin_2_rate: raw[5],
                    credit_rate: raw[6],
                    bonus: raw[7],
                    // Some Atomiswave conversions carry garbage here.
                    sequences: raw[8..]
                        .iter()
                        .map(|&i| texts.get(usize::from(i)).unwrap_or(&texts[0]).clone())
                        .collect(),
                };
                (region, defaults)
            })
            .collect())
    }

    /// Writes the defaults of the regions given, in the order given. A
    /// sequence text the header does not have yet is added to it.
    pub fn set_defaults(&mut self, all: &[(Region, EepromDefaults)]) -> Result<()> {
        self.check()?;
        for (region, defaults) in all {
            if *region != defaults.region {
                return Err(Error::Logic(format!(
                    "Logic error, region key {region} does not match defaults region value {defaults}!"
                )));
            }
            let at = DEFAULTS + 0x10 * *region as usize;
            self.data[at] = defaults.apply_settings.into();
            self.data[at + 1] = u8::from(defaults.force_vertical) | u8::from(defaults.force_silent) << 1;
            self.data[at + 2] = match defaults.chute.as_str() {
                "individual" => 1,
                "common" => 0,
                other => {
                    return Err(Error::rom(format!("Invalid chute type {other} in defaults!")));
                }
            };
            self.data[at + 3] = defaults.coin_setting;
            self.data[at + 4] = defaults.coin_1_rate;
            self.data[at + 5] = defaults.coin_2_rate;
            self.data[at + 6] = defaults.credit_rate;
            self.data[at + 7] = defaults.bonus;
            if defaults.sequences.len() > 8 {
                return Err(Error::rom("Invalid number of sequence texts for defaults, expected at most 8!"));
            }
            self.data[at + 8..at + 16].fill(0);
            for (i, text) in defaults.sequences.iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                let mut texts = self.sequence_texts()?;
                let place = match texts.iter().position(|known| known == text) {
                    Some(place) => place,
                    None => {
                        let place = texts
                            .iter()
                            .position(String::is_empty)
                            .ok_or_else(|| Error::rom(format!("Not enough room in sequence text table for {text}!")))?;
                        texts[place].clone_from(text);
                        self.set_sequence_texts(&texts)?;
                        place
                    }
                };
                self.data[at + 8 + i] = place as u8;
            }
        }
        Ok(())
    }

    /// The build date. A part left at zero counts as 2000, January or the 1st.
    pub fn date(&self) -> Result<Date> {
        self.check()?;
        let year = u16::from_le_bytes([self.data[0x130], self.data[0x131]]);
        let or = |value: u8, other| if value == 0 { other } else { value };
        Date::new(if year == 0 { 2000 } else { year }, or(self.data[0x132], 1), or(self.data[0x133], 1))
    }

    pub fn set_date(&mut self, date: Date) -> Result<()> {
        self.check()?;
        self.data[0x130..0x132].copy_from_slice(&date.year.to_le_bytes());
        self.data[0x132] = date.month;
        self.data[0x133] = date.day;
        Ok(())
    }

    /// Four characters that should name the game, but often do not.
    pub fn serial(&self) -> Result<[u8; 4]> {
        self.check()?;
        Ok(self.u32(0x134).to_le_bytes())
    }

    pub fn set_serial(&mut self, serial: &[u8]) -> Result<()> {
        self.check()?;
        if serial.len() != 4 {
            return Err(Error::rom("Serial length should be 4 bytes!"));
        }
        if serial[0] != b'B' {
            return Err(Error::rom("Serial should start with B!"));
        }
        self.data[0x134..0x138].copy_from_slice(serial);
        Ok(())
    }

    pub fn regions(&self) -> Result<Vec<Region>> {
        self.check()?;
        Ok(Region::ALL.into_iter().filter(|&region| self.data[0x428] >> region as u8 & 1 != 0).collect())
    }

    pub fn set_regions(&mut self, regions: &[Region]) -> Result<()> {
        self.check()?;
        self.data[0x428] = regions.iter().fold(0, |mask, &region| mask | 1 << region as u8);
        Ok(())
    }

    /// The set bits of a byte, named, or every name when none is set.
    fn choices<T: Copy>(&self, at: usize, names: &[T]) -> Vec<T> {
        let mask = self.data[at];
        let set = |(bit, &name): (usize, &T)| (mask == 0 || mask >> bit & 1 != 0).then_some(name);
        names.iter().enumerate().filter_map(set).collect()
    }

    /// The numbers of players the game allows.
    pub fn players(&self) -> Result<Vec<u8>> {
        self.check()?;
        Ok(self.choices(0x429, &[1, 2, 3, 4]))
    }

    pub fn set_players(&mut self, players: &[i64]) -> Result<()> {
        self.check()?;
        let mut mask = 0;
        for &player in players {
            if !(1..=4).contains(&player) {
                return Err(Error::rom(format!("Number of players {player} not valid!")));
            }
            mask |= 1 << (player - 1);
        }
        self.data[0x429] = mask;
        Ok(())
    }

    /// The monitor frequencies the game allows, in kHz, lowest first.
    pub fn frequencies(&self) -> Result<Vec<u8>> {
        self.check()?;
        let mut frequencies = self.choices(0x42A, &[31, 15]);
        frequencies.reverse();
        Ok(frequencies)
    }

    pub fn set_frequencies(&mut self, frequencies: &[i64]) -> Result<()> {
        self.check()?;
        let mut mask = 0;
        for &frequency in frequencies {
            mask |= match frequency {
                31 => 1,
                15 => 2,
                _ => {
                    return Err(Error::rom(format!("Monitor frequency {frequency} not valid!")));
                }
            };
        }
        self.data[0x42A] = mask;
        Ok(())
    }

    /// `horizontal`, `vertical` or both.
    pub fn orientations(&self) -> Result<Vec<&'static str>> {
        self.check()?;
        Ok(self.choices(0x42B, &["horizontal", "vertical"]))
    }

    pub fn set_orientations(&mut self, orientations: &[&str]) -> Result<()> {
        self.check()?;
        let mut mask = 0;
        for &orientation in orientations {
            mask |= match orientation {
                "horizontal" => 1,
                "vertical" => 2,
                _ => {
                    return Err(Error::rom(format!("Monitor orientation {orientation} not valid!")));
                }
            };
        }
        self.data[0x42B] = mask;
        Ok(())
    }

    /// Whether each player has a service button: `individual` or `common`.
    pub fn service_type(&self) -> Result<&'static str> {
        self.check()?;
        Ok(if self.data[0x42D] != 0 { "individual" } else { "common" })
    }

    pub fn set_service_type(&mut self, service_type: &str) -> Result<()> {
        self.check()?;
        self.data[0x42D] = match service_type {
            "individual" => 1,
            "common" => 0,
            _ => {
                return Err(Error::rom(format!("Service type {service_type} not valid!")));
            }
        };
        Ok(())
    }

    fn executable(&self, sections: usize, entrypoint: usize) -> Result<Executable> {
        self.check()?;
        Ok(Executable {
            entrypoint: self.u32(entrypoint),
            sections: (0..MAX_SECTIONS)
                .map(|i| sections + 12 * i)
                .take_while(|&at| self.u32(at) != u32::MAX)
                .map(|at| Section { offset: self.u32(at), load_address: self.u32(at + 4), length: self.u32(at + 8) })
                .collect(),
        })
    }

    fn put_executable(&mut self, sections: usize, entrypoint: usize, executable: &Executable) -> Result<()> {
        self.check()?;
        if executable.sections.len() > MAX_SECTIONS {
            return Err(Error::rom("Cannot have more than 8 load sections in an executable!"));
        }
        for (i, section) in executable.sections.iter().enumerate() {
            let at = sections + 12 * i;
            self.put_u32(at, section.offset);
            self.put_u32(at + 4, section.load_address);
            self.put_u32(at + 8, section.length);
        }
        if executable.sections.len() < MAX_SECTIONS {
            // Marks the end, so nothing left over is loaded.
            self.put_u32(sections + 12 * executable.sections.len(), u32::MAX);
        }
        self.put_u32(entrypoint, executable.entrypoint);
        Ok(())
    }

    /// What runs when the cabinet starts the game.
    pub fn main_executable(&self) -> Result<Executable> {
        self.executable(MAIN, MAIN_ENTRY)
    }

    pub fn set_main_executable(&mut self, executable: &Executable) -> Result<()> {
        self.put_executable(MAIN, MAIN_ENTRY, executable)
    }

    /// What runs when someone opens the game's test menu.
    pub fn test_executable(&self) -> Result<Executable> {
        self.executable(TEST, TEST_ENTRY)
    }

    pub fn set_test_executable(&mut self, executable: &Executable) -> Result<()> {
        self.put_executable(TEST, TEST_ENTRY, executable)
    }
}
