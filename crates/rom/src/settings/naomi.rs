//! A cabinet's system settings and a game's own, read from and written to an
//! EEPROM with the help of definition files.
//! Ported from `naomi/settings/settings.py` by DragonMinded (public domain,
//! commit 7283a49).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::json::Json;
use super::model::{Settings, SettingsConfig, object};
use crate::data::RomData;
use crate::eeprom::{self, Eeprom};
use crate::error::{Error, Result};
use crate::header::{Header, Region};

const SYSTEM_FILE: &str = "system.settings";

macro_rules! built_in {
    ($($name:literal),+) => {
        [$(($name, include_bytes!(concat!("../../assets/definitions/", $name)).as_slice())),+]
    };
}

/// The definition files that ship with the source.
const BUILT_IN: [(&str, &[u8]); 7] = built_in![
    "BAC0.settings",
    "BAU0.settings",
    "BBG0.settings",
    "BBN1.settings",
    "BDF0.settings",
    "BDM0.settings",
    "system.settings"
];

/// Whether Booty knows what this game's own settings are.
pub(crate) fn has_definition(serial: [u8; 4]) -> bool {
    BUILT_IN.iter().any(|(name, _)| name.strip_suffix(".settings").is_some_and(|own| own.as_bytes() == serial))
}

/// A definition file, on disk or built in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefinitionFile {
    Path(PathBuf),
    BuiltIn(&'static [u8]),
}

impl DefinitionFile {
    fn config(&self, name: &str) -> Result<SettingsConfig> {
        let bytes = match self {
            DefinitionFile::Path(path) => fs::read(path)?,
            DefinitionFile::BuiltIn(bytes) => bytes.to_vec(),
        };
        let text = String::from_utf8(bytes).map_err(|_| Error::Encoding("UTF-8"))?;
        SettingsConfig::from_data(name, &text)
    }
}

pub type DefinitionFiles = BTreeMap<String, DefinitionFile>;

/// What an EEPROM's halves are called in JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Unknown,
    System,
    Game,
}

impl SettingKind {
    pub fn name(self) -> &'static str {
        match self {
            SettingKind::Unknown => "unknown",
            SettingKind::System => "system",
            SettingKind::Game => "game",
        }
    }
}

/// Everything in one game's EEPROM.
#[derive(Clone, Debug, PartialEq)]
pub struct NaomiSettings {
    pub serial: [u8; 4],
    pub system: Settings,
    pub game: Settings,
}

impl NaomiSettings {
    pub fn new(serial: [u8; 4], mut system: Settings, mut game: Settings) -> Self {
        system.kind = Some(SettingKind::System.name().to_owned());
        game.kind = Some(SettingKind::Game.name().to_owned());
        NaomiSettings { serial, system, game }
    }

    /// Reads settings saved with `to_json`, using these definition files.
    pub fn from_json(files: &DefinitionFiles, json: &Json, context: &[String]) -> Result<Self> {
        let system_file = files.get(SYSTEM_FILE).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "system.settings does not seem to exist in settings definition directory!",
            )
        })?;
        let bad = |key: &str, value: &Json| Error::Json {
            message: format!("\"{key}\" key in JSON has invalid data \"{}\"!", value.text()),
            context: context.to_vec(),
        };
        let serial = json.get("serial")?;
        let serial = match serial {
            Json::Text(text) if text.chars().count() == 4 => text,
            other => return Err(bad("serial", other)),
        };
        let serial: [u8; 4] = serial.as_bytes().try_into().map_err(|_| Error::Encoding("ASCII"))?;
        let section = |key: &str| match json.get(key)? {
            object @ Json::Object(_) => Ok(object),
            other => Err(bad(key, other)),
        };
        let (game, system) = (section("game")?, section("system")?);

        let system_config = system_file.config(SYSTEM_FILE)?;
        let game_config = game_config(files, &serial)?.unwrap_or_else(SettingsConfig::blank);
        let within = |kind: SettingKind| {
            let mut context = context.to_vec();
            context.push(kind.name().to_owned());
            context
        };
        let read = |config, json, kind: SettingKind| {
            Settings::from_json(config, json, &within(kind), Some(kind.name()), false)
        };
        let system = read(system_config, system, SettingKind::System)?;
        let game = read(game_config, game, SettingKind::Game)?;
        Ok(NaomiSettings::new(serial, system, game))
    }

    pub fn to_json(&self) -> Result<Json> {
        Ok(object([
            ("serial", ascii(&self.serial)?.into()),
            ("system", self.system.to_json()),
            ("game", self.game.to_json()),
        ]))
    }
}

fn ascii(serial: &[u8]) -> Result<&str> {
    std::str::from_utf8(serial).ok().filter(|serial| serial.is_ascii()).ok_or(Error::Encoding("ASCII"))
}

/// A game's definition file, if there is one for this serial.
fn game_config(files: &DefinitionFiles, serial: &[u8]) -> Result<Option<SettingsConfig>> {
    let name = format!("{}.settings", ascii(serial)?);
    files.get(&name).map(|file| file.config(&name)).transpose()
}

#[derive(Clone, Debug)]
enum Home {
    Directory(PathBuf),
    BuiltIn,
}

/// Turns EEPROMs into settings and back.
#[derive(Clone, Debug)]
pub struct SettingsManager {
    home: Home,
}

impl SettingsManager {
    /// Uses the definition files in `directory`.
    pub fn new(directory: &Path) -> Self {
        SettingsManager { home: Home::Directory(directory.to_owned()) }
    }

    /// Uses the definition files that come with Booty.
    pub fn built_in() -> Self {
        SettingsManager { home: Home::BuiltIn }
    }

    /// Every definition file there is, by name.
    pub fn files(&self) -> Result<DefinitionFiles> {
        let Home::Directory(directory) = &self.home else {
            return Ok(BUILT_IN
                .into_iter()
                .map(|(name, bytes)| (name.to_owned(), DefinitionFile::BuiltIn(bytes)))
                .collect());
        };
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            // A name that is not text cannot be one a serial leads to.
            let name = path.file_name().and_then(|name| name.to_str());
            if let Some(name) = name
                && name.ends_with(".settings")
                && path.is_file()
            {
                files.insert(name.to_owned(), DefinitionFile::Path(path.clone()));
            }
        }
        Ok(files)
    }

    /// The files that matter to one game: its own, if any, and the system's.
    pub fn files_for_serial(&self, serial: &[u8]) -> Result<DefinitionFiles> {
        let own = format!("{}.settings", ascii(serial)?);
        let mut files = self.files()?;
        files.retain(|name, _| *name == own || name == SYSTEM_FILE);
        Ok(files)
    }

    pub fn files_for_rom(&self, header: &Header) -> Result<DefinitionFiles> {
        self.files_for_serial(&header.serial()?)
    }

    pub fn files_for_eeprom(&self, data: &[u8]) -> Result<DefinitionFiles> {
        self.files_for_serial(&Eeprom::new(data)?.serial())
    }

    /// The settings a game starts with, going by its definition file alone.
    pub fn from_serial(&self, serial: &[u8]) -> Result<NaomiSettings> {
        self.first_settings(serial, None)
    }

    /// The settings a game starts with on a cabinet of this region.
    pub fn from_rom(&self, header: &Header, region: Region) -> Result<NaomiSettings> {
        let serial = header.serial()?;
        let defaults = header.defaults()?;
        self.first_settings(&serial, defaults.get(&region))
    }

    fn first_settings(&self, serial: &[u8], system: Option<&crate::header::EepromDefaults>) -> Result<NaomiSettings> {
        let game = game_config(&self.files()?, serial)?.map(|config| config.defaults()).transpose()?;
        let mut eeprom = Eeprom::default_for(serial, system, game.as_deref())?;
        self.from_eeprom(&eeprom.data())
    }

    pub fn from_eeprom(&self, data: &[u8]) -> Result<NaomiSettings> {
        let eeprom = Eeprom::new(data)?;
        let files = self.files()?;
        let system = files
            .get(SYSTEM_FILE)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, SYSTEM_FILE))?
            .config(SYSTEM_FILE)?;
        let game = game_config(&files, &eeprom.serial())?.unwrap_or_else(SettingsConfig::blank);
        let read = |mut config: SettingsConfig, half: eeprom::Part, kind: SettingKind| {
            Settings::from_config(&mut config, &half.data(&eeprom), Some(kind.name()), false)
        };
        let system = read(system, eeprom.system(), SettingKind::System)?;
        let game = read(game, eeprom.game(), SettingKind::Game)?;
        Ok(NaomiSettings::new(eeprom.serial(), system, game))
    }

    /// Reads settings from an EEPROM kept in a file of its own.
    pub fn from_eeprom_file(&self, file: &impl RomData) -> Result<NaomiSettings> {
        self.from_eeprom(&Eeprom::load(file)?.data())
    }

    pub fn from_json(&self, json: &Json, context: &[String]) -> Result<NaomiSettings> {
        NaomiSettings::from_json(&self.files()?, json, context)
    }

    /// The EEPROM these settings make.
    pub fn to_eeprom(&self, settings: &NaomiSettings) -> Result<[u8; eeprom::SIZE]> {
        let mut eeprom = Eeprom::default_for(&settings.serial, None, None)?;
        eeprom.set_length(settings.game.length()? as i64)?;
        for (half, settings) in [(eeprom.system(), &settings.system), (eeprom.game(), &settings.game)] {
            // A game without settings of its own has no game half to fill.
            if half.valid(&eeprom) {
                half.set_data(&mut eeprom, &settings.to_bytes()?)?;
            }
        }
        Ok(eeprom.data())
    }
}
