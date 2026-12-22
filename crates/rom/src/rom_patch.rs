//! Attaching settings and SRAM to a game, so that the cabinet gets them
//! every time it boots. Ported from `naomi/rom_patch.py` by DragonMinded
//! (public domain, commit 7283a49).
//!
//! Settings travel with a small program, the trojan, that is added to the
//! end of the game and runs first. It writes the settings to the cabinet's
//! EEPROM and then starts the game.

use std::fmt;

use crate::data::RomData;
use crate::eeprom;
use crate::error::{Error, Result};
use crate::header::{Header, Section};

/// The compiled trojan that ships with the source
/// (`homebrew/settingstrojan/settingstrojan.bin`).
pub const DEFAULT_TROJAN: &[u8] = include_bytes!("../assets/settingstrojan.bin");

/// What was done to the game's layout, for whoever wants to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Overwriting,
    Attaching,
    Moving,
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Note::Overwriting => "Overwriting old section in existing ROM section.",
            Note::Attaching => "Attaching section to a new ROM section at the end of the file.",
            Note::Moving => {
                "Zeroing out old section in existing ROM section and attaching new section to the \
                 end of the file."
            }
        })
    }
}

/// The settings block inside a trojan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Where the game itself starts.
    pub original_start: u32,
    /// Where the trojan is loaded.
    pub trojan_start: u32,
    pub debug: bool,
    /// Year, month and day the trojan was built.
    pub date: (u32, u32, u32),
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Reads the settings block at `at`, if that is what is there.
fn config_at(data: &impl RomData, at: i64) -> Result<Option<Config>> {
    let marked =
        |from: i64| -> Result<bool> { Ok(data.part(at + from, at + from + 4)?.iter().all(|&byte| byte == 0xEE)) };
    if !marked(0)? || !marked(24)? {
        return Ok(None);
    }
    let raw = data.part(at + 4, at + 24)?;
    if raw.len() != 20 {
        return Err(Error::Struct);
    }
    let debug = u32_at(&raw, 12);
    if !matches!(debug, 0 | 1 | 0xDDDD_DDDD) {
        return Ok(None);
    }
    let date = u32_at(&raw, 16);
    Ok(Some(Config {
        original_start: u32_at(&raw, 0),
        trojan_start: u32_at(&raw, 4),
        debug: debug != 0,
        date: (date / 10000, date / 100 % 100, date % 100),
    }))
}

/// Finds the settings block of a trojan between `start` and `end`. An `end`
/// of zero means the end of the data.
pub fn get_config(data: &impl RomData, start: Option<i64>, end: Option<i64>) -> Result<Config> {
    let mut start = start.unwrap_or(0);
    let end = match end {
        None | Some(0) => data.size()?,
        Some(end) => end,
    };
    while let Some(at) = data.find_marker(start, end)? {
        if let Some(config) = config_at(data, at)? {
            return Ok(config);
        }
        start = at + 1;
    }
    Err(Error::patcher("Couldn't find config in executable!"))
}

/// Replaces the bytes at `at`.
pub fn change(data: &mut impl RomData, bytes: &[u8], at: i64) -> Result<()> {
    data.overwrite(at, bytes)
}

/// Puts `replacement` over the first run of `sentinel` bytes long enough.
pub fn patch_bytesequence(data: &mut impl RomData, sentinel: u8, replacement: &[u8]) -> Result<()> {
    let at = data
        .find_room(sentinel, replacement.len())?
        .ok_or_else(|| Error::patcher("Couldn't find spot to patch in data!"))?;
    change(data, replacement, at)
}

/// The end of the image, as a header stores it.
fn end_of(data: &impl RomData) -> Result<u32> {
    u32::try_from(data.size()?).map_err(|_| Error::Struct)
}

fn length_of(bytes: &[u8]) -> Result<u32> {
    u32::try_from(bytes.len()).map_err(|_| Error::Struct)
}

/// Loads `new` at `location` when the game starts, replacing what the image
/// already loads there. `header`, when given, is used in place of the
/// image's own and is updated.
pub fn add_or_update_section<D: RomData>(
    data: &D,
    location: u32,
    new: &[u8],
    header: Option<&mut Header>,
    notes: &mut dyn FnMut(Note),
) -> Result<D> {
    let mut data = data.clone();
    let mut own;
    let header = match header {
        Some(header) => header,
        None => {
            own = Header::of(&data)?;
            &mut own
        }
    };
    let mut executable = header.main_executable()?;
    let found = executable.sections.iter().find(|section| section.load_address == location);
    if let Some(section) = found {
        if section.length as usize != new.len() {
            return Err(Error::patcher("Found section in executable, but it is the wrong size!"));
        }
        notes(Note::Overwriting);
        data.overwrite(section.offset.into(), new)?;
        return Ok(data);
    }
    if executable.sections.len() >= 8 {
        return Err(Error::patcher("ROM already has the maximum number of sections!"));
    }
    notes(Note::Attaching);
    executable.sections.push(Section { offset: end_of(&data)?, length: length_of(new)?, load_address: location });
    header.set_main_executable(&executable)?;
    data.overwrite(0, header.data())?;
    data.append(new)?;
    Ok(data)
}

/// Fills in the trojan's blanks: where the game starts, what to write, and
/// how to behave.
fn arm(trojan: &[u8], entrypoint: u32, chunk: &[u8], options: u32, debug: u32) -> Result<Vec<u8>> {
    let mut trojan = trojan.to_vec();
    patch_bytesequence(&mut trojan, 0xAA, &entrypoint.to_le_bytes())?;
    if !chunk.is_empty() {
        patch_bytesequence(&mut trojan, 0xBB, chunk)?;
    }
    patch_bytesequence(&mut trojan, 0xCF, &options.to_le_bytes())?;
    patch_bytesequence(&mut trojan, 0xDD, &debug.to_le_bytes())?;
    Ok(trojan)
}

/// Adds the trojan to a game, or renews the one it has, and makes it run
/// first. `header`, when given, is used in place of the image's own and is
/// updated.
pub fn add_or_update_trojan<D: RomData>(
    data: &D,
    trojan: &[u8],
    debug: u32,
    options: u32,
    chunk: &[u8],
    header: Option<&mut Header>,
    notes: &mut dyn FnMut(Note),
) -> Result<D> {
    let mut data = data.clone();
    let mut own;
    let header = match header {
        Some(header) => header,
        None => {
            own = Header::of(&data)?;
            &mut own
        }
    };
    let mut executable = header.main_executable()?;
    let location = get_config(&trojan.to_vec(), None, None)?.trojan_start;

    let found = executable.sections.iter_mut().find(|section| section.load_address == location);
    if let Some(section) = found {
        // The header starts the old trojan now; only that one still knows
        // where the game starts.
        let old = get_config(&data, Some(section.offset.into()), Some(section.end()))?;
        let armed = arm(trojan, old.original_start, chunk, options, debug)?;
        if section.end() == data.size()? {
            notes(Note::Overwriting);
            data.cut(section.offset.into())?;
        } else {
            notes(Note::Moving);
            // No real trojan is near this size, and neither is this image's
            // room for changes.
            if section.length as usize > crate::changes::MAX_CHANGED {
                return Err(Error::Limit("the settings program in this game"));
            }
            let zeros = vec![0; section.length as usize];
            change(&mut data, &zeros, section.offset.into())?;
            section.offset = end_of(&data)?;
        }
        section.length = length_of(&armed)?;
        data.append(&armed)?;
    } else {
        if executable.sections.len() >= 8 {
            return Err(Error::patcher("ROM already has the maximum number of init sections!"));
        }
        notes(Note::Attaching);
        let armed = arm(trojan, executable.entrypoint, chunk, options, debug)?;
        executable.sections.push(Section {
            offset: end_of(&data)?,
            length: length_of(&armed)?,
            load_address: location,
        });
        data.append(&armed)?;
    }

    executable.entrypoint = location;
    header.set_main_executable(&executable)?;
    data.overwrite(0, header.data())?;
    Ok(data)
}

/// What a game says about the settings attached to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsInfo {
    pub enable_debugging: bool,
    /// Year, month and day the trojan was built.
    pub date: (u32, u32, u32),
}

/// Attaches settings and SRAM to one game, and finds them again.
pub struct SettingsPatcher<D> {
    data: D,
    trojan: Option<Vec<u8>>,
    header: Option<Header>,
    has_sram: Option<bool>,
    has_eeprom: Option<bool>,
}

impl<D: RomData> SettingsPatcher<D> {
    /// Where the cabinet keeps its battery-backed memory.
    pub const SRAM_LOCATION: u32 = 0x20_0000;
    pub const SRAM_SIZE: u32 = 32768;
    pub const EEPROM_SIZE: usize = eeprom::SIZE;
    pub const MAX_TROJAN_SIZE: u32 = 512 * 1024;

    pub fn new(data: &D, trojan: Option<&[u8]>) -> Result<Self> {
        if trojan.is_some_and(|trojan| trojan.len() > Self::MAX_TROJAN_SIZE as usize) {
            return Err(Error::logic("Logic error! Adjust the max trojan size to match the compiled tojan!"));
        }
        Ok(SettingsPatcher {
            data: data.clone(),
            trojan: trojan.map(<[u8]>::to_vec),
            header: None,
            has_sram: None,
            has_eeprom: None,
        })
    }

    pub fn data(&self) -> &D {
        &self.data
    }

    pub fn into_data(self) -> D {
        self.data
    }

    /// The game's header, as this patcher will write it.
    pub fn rom(&mut self) -> Result<&mut Header> {
        let header = match self.header.take() {
            Some(header) => header,
            None => Header::of(&self.data)?,
        };
        Ok(self.header.insert(header))
    }

    pub fn serial(&mut self) -> Result<[u8; 4]> {
        self.rom()?.serial()
    }

    /// The pieces the game starts in, which is where a trojan would be.
    /// Pieces too large to be one are left out.
    fn first_run(&mut self) -> Result<Vec<Section>> {
        let executable = self.rom()?.main_executable()?;
        let entry = executable.entrypoint;
        Ok(executable
            .sections
            .into_iter()
            .filter(|section| {
                let start = section.load_address;
                entry >= start
                    && u64::from(entry) < u64::from(start) + u64::from(section.length)
                    && section.length <= Self::MAX_TROJAN_SIZE
            })
            .collect())
    }

    fn config_in(&self, section: &Section) -> Result<Option<Config>> {
        match get_config(&self.data, Some(section.offset.into()), Some(section.end())) {
            Ok(config) => Ok(Some(config)),
            // A file that cannot be read is not a file without settings.
            Err(error @ Error::Io(_)) => Err(error),
            Err(_) => Ok(None),
        }
    }

    pub fn has_eeprom(&mut self) -> Result<bool> {
        if self.has_eeprom.is_none() {
            self.has_eeprom = Some(self.eeprom_info()?.is_some());
        }
        Ok(self.has_eeprom == Some(true))
    }

    pub fn eeprom_info(&mut self) -> Result<Option<SettingsInfo>> {
        for section in self.first_run()? {
            if let Some(config) = self.config_in(&section)? {
                return Ok(Some(SettingsInfo { enable_debugging: config.debug, date: config.date }));
            }
        }
        Ok(None)
    }

    /// The settings attached to the game, if any.
    pub fn get_eeprom(&mut self) -> Result<Option<Vec<u8>>> {
        let sections = self.first_run()?;
        let serial = self.rom()?.serial()?;
        for section in sections {
            if self.config_in(&section)?.is_none() {
                continue;
            }
            // One window at a time, as the source reads: with changes laid over
            // a file, a longer read can see less (parity/rom/deviations.md).
            let size = Self::EEPROM_SIZE as i64;
            for at in i64::from(section.offset)..section.end() - (size - 1) {
                let window = self.data.part(at, at + size)?;
                if eeprom::validate(&window, Some(serial)) {
                    self.has_eeprom = Some(true);
                    return Ok(Some(window));
                }
            }
        }
        self.has_eeprom = Some(false);
        Ok(None)
    }

    /// Makes the game write these settings to the cabinet at every boot.
    pub fn put_eeprom(&mut self, eeprom: &[u8], enable_debugging: bool, notes: &mut dyn FnMut(Note)) -> Result<()> {
        // Kept only once everything has worked, unless it was known already.
        let mut header = match &self.header {
            Some(header) => header.clone(),
            None => Header::of(&self.data)?,
        };
        if eeprom.len() != Self::EEPROM_SIZE {
            return Err(Error::patcher("Invalid EEPROM size to attach to a Naomi ROM!"));
        }
        let serial = header.serial()?;
        if !eeprom::validate(eeprom, Some(serial)) {
            return Err(Error::patcher("EEPROM is incorrectly formed!"));
        }
        if eeprom[3..7] != serial || eeprom[21..25] != serial {
            return Err(Error::patcher("EEPROM is not for this game!"));
        }
        let trojan = self
            .trojan
            .as_deref()
            .filter(|trojan| !trojan.is_empty())
            .ok_or_else(|| Error::patcher("Cannot have an empty trojan when attaching EEPROM settings!"))?;
        self.data =
            add_or_update_trojan(&self.data, trojan, enable_debugging.into(), 0, eeprom, Some(&mut header), notes)?;
        self.header = Some(header);
        self.has_eeprom = Some(true);
        Ok(())
    }

    fn sram_section(&mut self) -> Result<Option<Section>> {
        let sections = self.rom()?.main_executable()?.sections;
        Ok(sections
            .into_iter()
            .find(|section| section.load_address == Self::SRAM_LOCATION && section.length == Self::SRAM_SIZE))
    }

    pub fn has_sram(&mut self) -> Result<bool> {
        if self.has_sram.is_none() {
            self.has_sram = Some(self.sram_section()?.is_some());
        }
        Ok(self.has_sram == Some(true))
    }

    /// The battery-backed memory attached to the game, if any.
    pub fn get_sram(&mut self) -> Result<Option<Vec<u8>>> {
        let section = self.sram_section()?;
        self.has_sram = Some(section.is_some());
        section.map(|section| self.data.part(section.offset.into(), section.end())).transpose()
    }

    /// Makes the game load this battery-backed memory at every boot.
    pub fn put_sram(&mut self, sram: &[u8], notes: &mut dyn FnMut(Note)) -> Result<()> {
        let mut header = match &self.header {
            Some(header) => header.clone(),
            None => Header::of(&self.data)?,
        };
        if sram.len() != Self::SRAM_SIZE as usize {
            return Err(Error::patcher("Invalid SRAM size to attach to a Naomi ROM!"));
        }
        // The source says so before it has tried, and so does this.
        self.has_sram = Some(true);
        self.data = add_or_update_section(&self.data, Self::SRAM_LOCATION, sram, Some(&mut header), notes)?;
        self.header = Some(header);
        Ok(())
    }
}
