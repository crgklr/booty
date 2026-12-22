//! Settings: their names, sizes, allowed values and current values, and
//! turning them into bytes and back.
//! Ported from `settings/settings.py` by DragonMinded (public domain, commit
//! 7283a49).

use std::collections::BTreeMap;
use std::fmt;

use super::json::{Int, Json};
use crate::error::{Error, Result};

/// Stands in for the filename when a game has no definition file.
pub const NO_FILE: &str = "NO FILE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// Half a byte. These always come in pairs, high half first.
    Nibble,
    Byte,
}

impl Size {
    /// The source's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Size::Nibble => "NIBBLE",
            Size::Byte => "BYTE",
        }
    }
}

/// The values a setting allows and what each is called, in the order first
/// written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    entries: Vec<(i128, String)>,
    places: BTreeMap<i128, usize>,
}

impl Values {
    /// Adds a value, or renames it where it stands.
    pub fn insert(&mut self, value: i128, label: String) {
        if let Some(&place) = self.places.get(&value) {
            self.entries[place].1 = label;
        } else {
            self.places.insert(value, self.entries.len());
            self.entries.push((value, label));
        }
    }

    pub fn get(&self, value: i128) -> Option<&str> {
        self.places.get(&value).map(|&place| self.entries[place].1.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (i128, &str)> {
        self.entries.iter().map(|(value, label)| (*value, label.as_str()))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Makes a setting read-only depending on another setting's value.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadOnlyCondition {
    pub filename: String,
    /// The setting this applies to.
    pub setting: String,
    /// The setting it depends on.
    pub name: String,
    pub values: Vec<i128>,
    pub negate: bool,
}

impl ReadOnlyCondition {
    pub fn evaluate(&self, settings: &[Setting]) -> Result<bool> {
        let name = self.name.to_lowercase();
        let other =
            settings.iter().find(|setting| setting.name.to_lowercase() == name).ok_or_else(|| Error::SettingsSave {
                message: format!(
                    "The setting \"{}\" depends on the value for \"{}\" but that setting does not \
                     seem to exist! Perhaps you misspelled \"{}\"?",
                    self.setting, self.name, self.name
                ),
                filename: self.filename.clone(),
            })?;
        let listed = other.effective().is_some_and(|value| self.values.contains(&value));
        Ok(listed == self.negate)
    }
}

/// One rule for a setting's default.
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultCondition {
    pub name: String,
    pub values: Vec<i128>,
    pub negate: bool,
    pub default: Int,
}

/// Rules for a setting's default. The first that holds decides.
#[derive(Clone, Debug, PartialEq)]
pub struct DefaultConditionGroup {
    pub filename: String,
    pub setting: String,
    pub conditions: Vec<DefaultCondition>,
}

impl DefaultConditionGroup {
    pub fn evaluate(&self, settings: &[Setting]) -> Result<Int> {
        // Rules number in the thousands when a default copies another setting,
        // so each name is looked up once.
        let mut known: BTreeMap<&str, Vec<Option<i128>>> = BTreeMap::new();
        for condition in &self.conditions {
            let currents = known.entry(&condition.name).or_insert_with(|| {
                let name = condition.name.to_lowercase();
                settings.iter().filter(|setting| setting.name.to_lowercase() == name).map(Setting::effective).collect()
            });
            for current in currents {
                let listed = current.is_some_and(|value| condition.values.contains(&value));
                if listed != condition.negate {
                    return Ok(condition.default);
                }
            }
        }
        // The source lists these in no fixed order; here it is the order written.
        let mut names: Vec<String> = Vec::new();
        for condition in &self.conditions {
            let name = format!("\"{}\"", condition.name);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let names = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => names.concat(),
        };
        Err(Error::SettingsSave {
            message: format!(
                "The default for setting \"{}\" could not be determined! Perhaps you misspelled \
                 one of {names}, or you forgot a value?",
                self.setting
            ),
            filename: self.filename.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReadOnly {
    Always,
    Never,
    If(ReadOnlyCondition),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingDefault {
    Value(Int),
    If(DefaultConditionGroup),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub name: String,
    /// Where its bytes come among the others. It may be shown elsewhere.
    pub order: Int,
    pub size: Size,
    /// How many bytes. Always 1 for a nibble.
    pub length: Int,
    pub read_only: ReadOnly,
    pub values: Values,
    pub current: Option<Int>,
    pub default: Option<SettingDefault>,
}

impl Setting {
    /// Refuses a combination that cannot be.
    pub(crate) fn checked(self) -> Result<Self> {
        if (self.length.value > 1 && self.size != Size::Byte) || self.order.value < 0 {
            return Err(Error::logic("Logic error!"));
        }
        Ok(self)
    }

    /// The current value, or a plain default.
    fn effective(&self) -> Option<i128> {
        match (&self.current, &self.default) {
            (Some(current), _) => Some(current.value),
            (None, Some(SettingDefault::Value(default))) => Some(default.value),
            // A default that depends on others is not looked into.
            _ => None,
        }
    }

    pub(crate) fn default_value(&self, settings: &[Setting]) -> Result<Option<Int>> {
        match &self.default {
            None => Ok(None),
            Some(SettingDefault::Value(value)) => Ok(Some(*value)),
            Some(SettingDefault::If(group)) => group.evaluate(settings).map(Some),
        }
    }

    /// Whether this may be changed, given the settings around it.
    pub fn is_read_only(&self, settings: &[Setting]) -> Result<bool> {
        match &self.read_only {
            ReadOnly::Always => Ok(true),
            ReadOnly::Never => Ok(false),
            ReadOnly::If(condition) => condition.evaluate(settings),
        }
    }

    pub fn from_json(filename: &str, json: &Json, context: &[String]) -> Result<Self> {
        let bad = |key: &str, value: &Json, inner: Option<String>| {
            let mut context = context.to_vec();
            context.extend(inner);
            Error::Json { message: format!("\"{key}\" key in JSON has invalid data \"{}\"!", value.text()), context }
        };
        // A whole number, converting anything that will.
        let number = |json: &Json, key: &str, inner: Option<String>| {
            let value = json.get(key)?;
            if let Some(int) = value.as_int() {
                return Ok(int);
            }
            match value.to_int() {
                Ok(value) => Ok(value.into()),
                Err(error) if error.is_value() => Err(bad(key, value, inner)),
                Err(error) => Err(error),
            }
        };
        // The setting, values and flag of a condition.
        let condition = |json: &Json, inner: &str| {
            let bad = |key: &str, value: &Json| bad(key, value, Some(inner.to_owned()));
            let name = json.get("name")?;
            let Json::Text(name) = name else {
                return Err(bad("name", name));
            };
            let list = json.get("values")?;
            let Json::List(items) = list else {
                return Err(bad("values", list));
            };
            let values = items
                .iter()
                .map(Json::to_int)
                .collect::<Result<Vec<i128>>>()
                .map_err(|error| if error.is_value() { bad("values", list) } else { error })?;
            match json.get("negate")? {
                Json::Bool(negate) => Ok((name.clone(), values, *negate)),
                other => Err(bad("negate", other)),
            }
        };

        let name = json.get("name")?;
        let Json::Text(name) = name else {
            return Err(bad("name", name, None));
        };
        let size = json.get("size")?;
        let size = match size {
            Json::Text(text) if text == "NIBBLE" => Size::Nibble,
            Json::Text(text) if text == "BYTE" => Size::Byte,
            _ => return Err(bad("size", size, None)),
        };
        let length = number(json, "length", None)?;
        let order = number(json, "order", None)?;
        let current = match json.get("current")? {
            Json::Null => None,
            _ => Some(number(json, "current", None)?),
        };

        let mut values = Values::default();
        match json.get("values")? {
            Json::Null => {}
            Json::Object(entries) => {
                for (key, label) in entries {
                    let value = Json::from(key.as_str()).to_int().map_err(|error| {
                        if error.is_value() { bad("values", &Json::Object(entries.clone()), None) } else { error }
                    })?;
                    values.insert(value, label.text());
                }
            }
            other => return Err(bad("values", other, None)),
        }

        let read_only = match json.get("readonly")? {
            Json::Bool(true) => ReadOnly::Always,
            Json::Bool(false) => ReadOnly::Never,
            object @ Json::Object(_) => {
                let (other, values, negate) = condition(object, "readonly")?;
                ReadOnly::If(ReadOnlyCondition {
                    filename: filename.to_owned(),
                    setting: name.clone(),
                    name: other,
                    values,
                    negate,
                })
            }
            other => return Err(bad("readonly", other, None)),
        };

        let default = match json.get("default")? {
            Json::Null => None,
            Json::List(rules) => {
                let mut conditions = Vec::with_capacity(rules.len());
                for (i, rule) in rules.iter().enumerate() {
                    let inner = format!("default[{i}]");
                    let (name, values, negate) = condition(rule, &inner)?;
                    let default = number(rule, "default", Some(inner))?;
                    conditions.push(DefaultCondition { name, values, negate, default });
                }
                Some(SettingDefault::If(DefaultConditionGroup {
                    filename: filename.to_owned(),
                    setting: name.clone(),
                    conditions,
                }))
            }
            Json::Int(_) | Json::Bool(_) | Json::Text(_) => Some(SettingDefault::Value(number(json, "default", None)?)),
            other => return Err(bad("default", other, None)),
        };

        Setting { name: name.clone(), order, size, length, read_only, values, current, default }.checked()
    }

    pub fn to_json(&self) -> Json {
        let ints = |values: &[i128]| Json::List(values.iter().copied().map(Json::Int).collect());
        let read_only = match &self.read_only {
            ReadOnly::Always => Json::Bool(true),
            ReadOnly::Never => Json::Bool(false),
            ReadOnly::If(condition) => object([
                ("name", condition.name.as_str().into()),
                ("values", ints(&condition.values)),
                ("negate", Json::Bool(condition.negate)),
            ]),
        };
        let default = match &self.default {
            None => Json::Null,
            Some(SettingDefault::Value(value)) => (*value).into(),
            Some(SettingDefault::If(group)) => Json::List(
                group
                    .conditions
                    .iter()
                    .map(|condition| {
                        object([
                            ("name", condition.name.as_str().into()),
                            ("values", ints(&condition.values)),
                            ("default", condition.default.into()),
                            ("negate", Json::Bool(condition.negate)),
                        ])
                    })
                    .collect(),
            ),
        };
        object([
            ("name", self.name.as_str().into()),
            ("order", self.order.into()),
            ("size", self.size.name().into()),
            ("length", self.length.into()),
            (
                "values",
                Json::Object(self.values.iter().map(|(value, label)| (value.to_string(), label.into())).collect()),
            ),
            ("current", self.current.map_or(Json::Null, Json::from)),
            ("readonly", read_only),
            ("default", default),
        ])
    }
}

pub(super) fn object<const N: usize>(entries: [(&str, Json); N]) -> Json {
    Json::Object(entries.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_json().fmt(f)
    }
}

/// Puts a value in `length` bytes. It must fit.
pub(super) fn pack(value: i128, length: i128, big_endian: bool) -> Result<Vec<u8>> {
    let mut bytes = match length {
        1 => u8::try_from(value).map(|value| vec![value]),
        2 => u16::try_from(value).map(|value| value.to_le_bytes().to_vec()),
        4 => u32::try_from(value).map(|value| value.to_le_bytes().to_vec()),
        _ => return Err(Error::Struct),
    }
    .map_err(|_| Error::Struct)?;
    if big_endian {
        bytes.reverse();
    }
    Ok(bytes)
}

/// Walks half bytes in pairs, and says so when one is left alone.
pub(super) struct Pairs<'a> {
    /// The high half waiting for its low half, and its setting's name.
    pending: Option<(u8, &'a str)>,
    filename: &'a str,
}

impl<'a> Pairs<'a> {
    pub fn new(filename: &'a str) -> Self {
        Pairs { pending: None, filename }
    }

    /// Takes a half byte. Gives back the whole byte once there are two.
    pub fn push(&mut self, half: i128, name: &'a str) -> Option<u8> {
        let half = (half & 0xF) as u8;
        match self.pending.take() {
            None => {
                self.pending = Some((half << 4, name));
                None
            }
            Some((high, _)) => Some(high | half),
        }
    }

    pub fn waiting_name(&self) -> Option<&'a str> {
        self.pending.map(|(_, name)| name)
    }

    /// What to say when a whole-byte setting comes between two halves.
    pub fn interrupted(&self, name: &str) -> Option<String> {
        self.pending.map(|(_, half)| {
            format!(
                "The setting \"{name}\" follows a lonesome half-byte setting \"{half}\". \
                 Half-byte settings must always be in pairs!"
            )
        })
    }

    pub fn finish(&self) -> Result<()> {
        match self.pending {
            None => Ok(()),
            Some((_, name)) => Err(Error::SettingsSave {
                message: format!(
                    "The setting \"{name}\" is a lonesome half-byte setting. Half-byte settings \
                     must always be in pairs!"
                ),
                filename: self.filename.to_owned(),
            }),
        }
    }
}

/// The settings in the order their bytes come.
pub(super) fn in_order(settings: &[Setting]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..settings.len()).collect();
    order.sort_by_key(|&i| settings[i].order.value);
    order
}

/// What a definition file says: the settings, without values.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsConfig {
    pub filename: String,
    pub settings: Vec<Setting>,
}

impl SettingsConfig {
    /// For a game without a definition file.
    pub fn blank() -> Self {
        SettingsConfig { filename: NO_FILE.to_owned(), settings: Vec::new() }
    }

    /// The bytes a game would write for itself the first time.
    pub fn defaults(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut pairs = Pairs::new(&self.filename);
        for i in in_order(&self.settings) {
            let setting = &self.settings[i];
            let default = setting.default_value(&self.settings)?.map_or(0, |default| default.value);
            if setting.size == Size::Nibble {
                out.extend(pairs.push(default, &setting.name));
                continue;
            }
            let bad = |message| Error::SettingsSave { message, filename: self.filename.clone() };
            if let Some(message) = pairs.interrupted(&setting.name) {
                return Err(bad(message));
            }
            if !matches!(setting.length.value, 1 | 2 | 4) {
                return Err(bad(unsavable(setting)));
            }
            out.extend(pack(default, setting.length.value, false)?);
        }
        pairs.finish()?;
        Ok(out)
    }

    /// Reads the value of each setting, by its place in the list. What was read before an error is in `values`.
    fn read(&self, data: &[u8], big_endian: bool, values: &mut Vec<(usize, Int)>) -> Result<()> {
        let mut at = 0;
        let mut pairs = Pairs::new(&self.filename);
        for i in in_order(&self.settings) {
            let setting = &self.settings[i];
            let bad = |message| Error::SettingsParse { message, filename: self.filename.clone() };
            if setting.size == Size::Nibble {
                let shift = if pairs.waiting_name().is_some() { 0 } else { 4 };
                values.extend(data.get(at).map(|byte| (i, Int::from(i128::from(byte >> shift & 0xF)))));
                if pairs.push(0, &setting.name).is_some() {
                    at += 1;
                }
                continue;
            }
            if let Some(message) = pairs.interrupted(&setting.name) {
                return Err(bad(message));
            }
            let length = match setting.length.value {
                1 => 1,
                2 => 2,
                4 => 4,
                _ => {
                    return Err(bad(format!(
                        "Cannot parse setting \"{}\" with unrecognized size \"{}\"!",
                        setting.name, setting.length
                    )));
                }
            };
            if let Some(bytes) = data.get(at..at + length) {
                let join = |value: i128, &byte: &u8| value << 8 | i128::from(byte);
                let value = if big_endian { bytes.iter().fold(0, join) } else { bytes.iter().rev().fold(0, join) };
                values.push((i, value.into()));
            }
            at += length;
        }
        pairs.finish()
    }
}

fn unsavable(setting: &Setting) -> String {
    format!("Cannot save setting \"{}\" with unrecognized size {}!", setting.name, setting.length)
}

/// The settings in one part of an EEPROM, with their values.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub filename: String,
    pub settings: Vec<Setting>,
    /// What part this is, such as `system` or `game`.
    pub kind: Option<String>,
    pub big_endian: bool,
}

impl Settings {
    fn new(config: SettingsConfig, kind: Option<&str>, big_endian: bool) -> Self {
        Settings { filename: config.filename, settings: config.settings, kind: kind.map(str::to_owned), big_endian }
    }

    /// Reads the values out of `data`. As in the source, they stay in `config` too, those read before an error as well.
    pub fn from_config(config: &mut SettingsConfig, data: &[u8], kind: Option<&str>, big_endian: bool) -> Result<Self> {
        let mut values = Vec::with_capacity(config.settings.len());
        let result = config.read(data, big_endian, &mut values);
        for (i, value) in values {
            config.settings[i].current = Some(value);
        }
        result?;

        let settings = Settings::new(config.clone(), kind, big_endian);
        let length = settings.length()?;
        if length != data.len() {
            return Err(Error::SettingsParse {
                message: format!(
                    "Unexpected final size of {} section, expected {} bytes but definition file \
                     covers {length} bytes!",
                    kind.unwrap_or("unnamed"),
                    data.len()
                ),
                filename: settings.filename,
            });
        }
        Ok(settings)
    }

    fn unsavable(&self, message: String) -> Error {
        Error::SettingsSave { message, filename: self.filename.clone() }
    }

    /// How many bytes `to_bytes` gives.
    pub fn length(&self) -> Result<usize> {
        let mut length = 0;
        let mut pairs = Pairs::new(&self.filename);
        for i in in_order(&self.settings) {
            let setting = &self.settings[i];
            if setting.size == Size::Nibble {
                length += usize::from(pairs.push(0, &setting.name).is_some());
                continue;
            }
            if let Some(message) = pairs.interrupted(&setting.name) {
                return Err(self.unsavable(message));
            }
            length += match setting.length.value {
                1 => 1,
                2 => 2,
                4 => 4,
                _ => return Err(self.unsavable(unsavable(setting))),
            };
        }
        pairs.finish()?;
        Ok(length)
    }

    /// Takes the current values out of JSON made by `to_json`. Everything
    /// else comes from the definition file.
    pub fn from_json(
        mut config: SettingsConfig,
        json: &Json,
        context: &[String],
        kind: Option<&str>,
        big_endian: bool,
    ) -> Result<Self> {
        let bad = |key: &str, value: &Json| Error::Json {
            message: format!("\"{key}\" key in JSON has invalid data \"{}\"!", value.text()),
            context: context.to_vec(),
        };
        if let Some(kind) = kind {
            let given = json.get("type")?;
            if *given != Json::from(kind) {
                return Err(bad("type", given));
            }
        }
        let settings = json.get("settings")?;
        let Json::List(settings) = settings else {
            return Err(bad("settings", settings));
        };
        let filename = json.get("filename")?;
        if *filename != Json::from(config.filename.as_str()) {
            if *filename == Json::Null && config.filename == NO_FILE {
                return Ok(Settings::new(config, kind, big_endian));
            }
            return Err(bad("filename", filename));
        }

        let mut parsed: BTreeMap<String, Option<Int>> = BTreeMap::new();
        for (i, setting) in settings.iter().enumerate() {
            let mut context = context.to_vec();
            context.push(format!("settings[{i}]"));
            let setting = Setting::from_json(&config.filename, setting, &context)?;
            // The first of a name counts.
            parsed.entry(setting.name.to_lowercase()).or_insert(setting.current);
        }
        for setting in &mut config.settings {
            setting.current = *parsed.get(&setting.name.to_lowercase()).ok_or_else(|| Error::Json {
                message: format!("Setting \"{}\" could not be found in JSON!", setting.name),
                context: context.to_vec(),
            })?;
        }
        Ok(Settings::new(config, kind, big_endian))
    }

    pub fn to_json(&self) -> Json {
        let filename = if self.filename == NO_FILE { Json::Null } else { self.filename.as_str().into() };
        let mut entries = vec![
            ("filename".to_owned(), filename),
            ("settings".to_owned(), Json::List(self.settings.iter().map(Setting::to_json).collect())),
        ];
        if let Some(kind) = &self.kind {
            entries.push(("type".to_owned(), kind.as_str().into()));
        }
        Json::Object(entries)
    }

    /// The settings as they are stored. A read-only setting takes its
    /// default over its current value; others the other way around.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut pairs = Pairs::new(&self.filename);
        for i in in_order(&self.settings) {
            let setting = &self.settings[i];
            let default = setting.default_value(&self.settings)?;
            let value = if setting.is_read_only(&self.settings)? {
                default.or(setting.current)
            } else {
                setting.current.or(default)
            };
            let value = value
                .map(|value| value.value)
                .ok_or_else(|| self.unsavable(format!("Cannot save setting \"{}\" with a null value!", setting.name)));
            if setting.size == Size::Nibble {
                out.extend(pairs.push(value?, &setting.name));
                continue;
            }
            if let Some(message) = pairs.interrupted(&setting.name) {
                return Err(self.unsavable(message));
            }
            if !matches!(setting.length.value, 1 | 2 | 4) {
                return Err(self.unsavable(unsavable(setting)));
            }
            out.extend(pack(value?, setting.length.value, self.big_endian)?);
        }
        pairs.finish()?;
        Ok(out)
    }
}

impl fmt::Display for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_json().fmt(f)
    }
}
