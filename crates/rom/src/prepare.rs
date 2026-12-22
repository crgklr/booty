//! Builds the image that goes to the cabinet: the game file with patches,
//! settings and SRAM laid over it. The file itself is only ever read.
//!
//! The order is the source's own (`netboot/hostutils.py`, `_handle_patches`):
//! patches first, then settings, then SRAM.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};

use crate::binary_diff;
use crate::eeprom;
use crate::error::Error;
use crate::file_bytes::FileBytes;
use crate::generic_patch;
use crate::header::{Header, Region};
use crate::rom_patch::{DEFAULT_TROJAN, SettingsPatcher};
use crate::settings::model::Setting;
use crate::settings::naomi::SettingsManager;

/// A patch file: lines such as `1F40: 0C 00 -> 09 00`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// What to call it when it does not fit.
    pub name: String,
    pub lines: Vec<String>,
}

impl Patch {
    /// Takes the text of a patch file apart.
    pub fn new(name: impl Into<String>, text: &str) -> Self {
        let lines = text.split(['\n', '\r']).map(crate::text::strip).filter(|line| !line.is_empty());
        Patch { name: name.into(), lines: lines.map(str::to_owned).collect() }
    }

    /// The size of the file it is made for, if it says so.
    pub fn file_size(&self) -> Option<u64> {
        binary_diff::size(&self.lines).ok().flatten()?.try_into().ok()
    }
}

/// Which half of the EEPROM a setting is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// The cabinet's own, the same for every game.
    System,
    Game,
}

/// One setting to change from what the game starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub half: Half,
    /// The setting's name in its definition file.
    pub setting: String,
    /// The label of the value in the definition file, such as "Full Unlock".
    pub value: String,
}

impl Choice {
    pub fn new(half: Half, setting: impl Into<String>, value: impl Into<String>) -> Self {
        Choice { half, setting: setting.into(), value: value.into() }
    }

    /// Lets everyone play without coins.
    pub fn free_play() -> Self {
        Choice::new(Half::System, "Coin Assignments", "#27 (Free Play)")
    }
}

/// The EEPROM to write at every boot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EepromPlan {
    /// What the game starts with on a cabinet of this region, with changes.
    Choices { region: Region, choices: Vec<Choice> },
    /// One made or saved elsewhere.
    Saved(Vec<u8>),
}

/// What to do to a game before sending it. By default nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub patches: Vec<Patch>,
    /// Looks for the usual coin check and disarms it. Works on some games
    /// that have no settings definitions; the setting is better where it does.
    pub force_free_play: bool,
    /// The same for the sound a game makes while nobody plays.
    pub force_silent_attract: bool,
    pub eeprom: Option<EepromPlan>,
    pub sram: Option<Vec<u8>>,
}

/// Why a game cannot be prepared as asked. Nothing is ever left out quietly.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    #[error("the game file cannot be read: {0}")]
    File(#[source] Error),
    #[error("the patch \"{name}\" does not fit this file: {reason}")]
    Patch { name: String, reason: Error },
    #[error("free play cannot be forced on this game: {0}")]
    FreePlay(#[source] Error),
    #[error("this game cannot be silenced: {0}")]
    Silence(#[source] Error),
    #[error("there is no setting called \"{0}\" for this game")]
    UnknownSetting(String),
    #[error("the setting \"{setting}\" has no value \"{value}\"")]
    UnknownValue { setting: String, value: String },
    #[error("the setting \"{0}\" cannot be changed")]
    FixedSetting(String),
    #[error("settings cannot be attached to this game: {0}")]
    Settings(#[source] Error),
    #[error("saved memory cannot be attached to this game: {0}")]
    Sram(#[source] Error),
}

/// How a patch came to be in the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    AlreadyInFile,
}

/// Games that notice a changed header and freeze, with the patch that stops
/// them looking. From the source's `patches` folder.
const PROTECTED: [(&[u8; 4], &str, &str); 2] = [
    (b"BAC0", "CrazyTaxi_noprotect", include_str!("../assets/patches/CrazyTaxi_noprotect.binpatch")),
    (b"BAU0", "Jambo_Safari_noprotect", include_str!("../assets/patches/Jambo_Safari_noprotect.binpatch")),
];

/// Lays the changes in `request` over `file`. Reads only what the changes need.
pub fn prepare<H: Read + Seek>(file: H, request: &Request) -> Result<Image<H>, PrepareError> {
    let mut data = FileBytes::new(file).map_err(PrepareError::File)?;
    let mut patches = Vec::new();

    let attaching = request.eeprom.is_some() || request.sram.is_some();
    // A file that is no NAOMI game at all is refused below, when attaching.
    let serial = Header::of(&data).map_err(PrepareError::File)?.serial().ok();
    let disarm = PROTECTED
        .iter()
        .filter(|(game, ..)| attaching && serial == Some(**game))
        .map(|(_, name, text)| Patch::new(*name, text));
    for patch in disarm.chain(request.patches.iter().cloned()) {
        let outcome = apply(&mut data, &patch.lines).map_err(|reason| match reason {
            Error::Io(_) => PrepareError::File(reason),
            _ => PrepareError::Patch { name: patch.name.clone(), reason },
        })?;
        patches.push((patch.name, outcome));
    }
    if request.force_free_play {
        data = generic_patch::force_freeplay(&data).map_err(PrepareError::FreePlay)?;
    }
    if request.force_silent_attract {
        data = generic_patch::force_no_attract_sound(&data).map_err(PrepareError::Silence)?;
    }

    if attaching {
        let mut patcher = SettingsPatcher::new(&data, Some(DEFAULT_TROJAN)).map_err(PrepareError::Settings)?;
        if let Some(wanted) = &request.eeprom {
            let eeprom = match wanted {
                EepromPlan::Saved(bytes) => bytes.clone(),
                EepromPlan::Choices { region, choices } => {
                    let header = Header::of(&data).map_err(PrepareError::File)?;
                    choose(&header, *region, choices)?.to_vec()
                }
            };
            patcher.put_eeprom(&eeprom, false, &mut |_| ()).map_err(PrepareError::Settings)?;
        }
        if let Some(sram) = &request.sram {
            patcher.put_sram(sram, &mut |_| ()).map_err(PrepareError::Sram)?;
        }
        data = patcher.into_data();
    }
    let length = data.len().map_err(PrepareError::File)?;
    Ok(Image { data, at: 0, length, patches })
}

fn apply<H: Read + Seek>(data: &mut FileBytes<H>, lines: &[String]) -> Result<Outcome, Error> {
    let differences = binary_diff::differences(lines, false)?;
    if differences.is_empty() {
        return Err(Error::Diff("The patch changes nothing!".into()));
    }
    if let Some(message) = binary_diff::wrong_size(data, lines)? {
        return Err(Error::Diff(message));
    }
    // When a patch names a place twice, the last change is the one that stays.
    let wanted: BTreeMap<i128, u8> = differences.iter().map(|change| (change.offset, change.new)).collect();
    let mut there = true;
    for (&at, &byte) in &wanted {
        let mut now = [0];
        there = match u64::try_from(at) {
            Ok(at) => data.read_at(at, &mut now)? == 1 && now[0] == byte,
            Err(_) => false,
        };
        if !there {
            break;
        }
    }
    if there {
        return Ok(Outcome::AlreadyInFile);
    }
    *data = binary_diff::patch(data, lines, false, false)?;
    Ok(Outcome::Applied)
}

/// The EEPROM a game starts with, after these choices.
fn choose(header: &Header, region: Region, choices: &[Choice]) -> Result<[u8; eeprom::SIZE], PrepareError> {
    let manager = SettingsManager::built_in();
    let mut settings = manager.from_rom(header, region).map_err(PrepareError::Settings)?;
    for choice in choices {
        let part = match choice.half {
            Half::System => &mut settings.system,
            Half::Game => &mut settings.game,
        };
        let known = |setting: &Setting| setting.name == choice.setting;
        let setting = part
            .settings
            .iter_mut()
            .find(|setting| known(setting))
            .ok_or_else(|| PrepareError::UnknownSetting(choice.setting.clone()))?;
        let value = setting.values.iter().find(|(_, label)| *label == choice.value).map(|(value, _)| value);
        let value = value.ok_or_else(|| PrepareError::UnknownValue {
            setting: choice.setting.clone(),
            value: choice.value.clone(),
        })?;
        setting.current = Some(value.into());
    }
    // Checked last: one choice can open or close another.
    for choice in choices {
        let part = match choice.half {
            Half::System => &settings.system.settings,
            Half::Game => &settings.game.settings,
        };
        for setting in part.iter().filter(|setting| setting.name == choice.setting) {
            if setting.is_read_only(part).map_err(PrepareError::Settings)? {
                return Err(PrepareError::FixedSetting(choice.setting.clone()));
            }
        }
    }
    manager.to_eeprom(&settings).map_err(PrepareError::Settings)
}

/// A game ready to send. Reads like the changed file would.
pub struct Image<H> {
    data: FileBytes<H>,
    at: u64,
    length: u64,
    patches: Vec<(String, Outcome)>,
}

impl<H: Read + Seek> Image<H> {
    /// The length in bytes. It can be more than the file's.
    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// What became of each patch, in the order they were applied. The first
    /// can be one Booty added so that settings can be attached.
    pub fn patches(&self) -> &[(String, Outcome)] {
        &self.patches
    }

    /// The checksum the NetDIMM is told to expect. Reads the image once from
    /// start to end and leaves the reading position alone.
    pub fn crc(&self) -> io::Result<u32> {
        let mut hash = crc32fast::Hasher::new();
        let mut piece = vec![0; 1 << 16];
        let mut at = 0;
        loop {
            let count = self.read_at(at, &mut piece)?;
            if count == 0 {
                return Ok(!hash.finalize());
            }
            hash.update(&piece[..count]);
            at += count as u64;
        }
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<usize> {
        self.data.read_at(at, out).map_err(|error| match error {
            Error::Io(error) => error,
            other => io::Error::other(other),
        })
    }
}

impl<H: Read + Seek> Read for Image<H> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = self.read_at(self.at, out)?;
        self.at += count as u64;
        Ok(count)
    }
}

impl<H: Read + Seek> Seek for Image<H> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = to.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "position before the start"))?;
        Ok(self.at)
    }
}
