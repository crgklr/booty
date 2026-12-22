//! Reading settings definition files. The format is described in
//! `naomi/settings/definitions/README.md` of the source.
//! Ported from `settings/settings.py` by DragonMinded (public domain, commit
//! 7283a49).

use super::model::{
    DefaultCondition, DefaultConditionGroup, Pairs, ReadOnly, ReadOnlyCondition, Setting, SettingDefault,
    SettingsConfig, Size, Values, in_order,
};
use crate::error::{Error, Result};
use crate::text::{self, strip};

/// The most values one line may name, or rules it may stand for. Every value
/// of a two-byte setting fits many times over; the source would fill memory
/// with the four billion of a four-byte one.
pub const MAX_RANGE: i128 = 1 << 20;

/// The most hexadecimal digits a value is written with.
const MAX_DIGITS: i128 = 1024;

const ESCAPE: &str = "__ESCAPED__";

/// Hides characters after a backslash from the splitting that follows.
fn escape(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut escaped = false;
    for c in line.chars() {
        if escaped {
            let hidden = text::base64_encode(c.encode_utf8(&mut [0; 4]).as_bytes());
            out.push_str(&format!("{ESCAPE}{hidden}__"));
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else {
            out.push(c);
        }
    }
    out
}

fn unescape(text: &str) -> Result<String> {
    let mut text = text.to_owned();
    while let Some((before, after)) = text.split_once(ESCAPE) {
        let (hidden, after) = after
            .split_once("__")
            .ok_or_else(|| Error::logic("Logic error, expected second __ to find escaped character!"))?;
        let shown = String::from_utf8(text::base64_decode(hidden)?).map_err(|_| Error::Encoding("UTF-8"))?;
        text = format!("{before}{shown}{after}");
    }
    Ok(text)
}

/// Hexadecimal digits, which may be spaced out.
fn hex(text: &str) -> Result<i128> {
    text::int(&strip(text).replace([' ', '\t'], ""), 16)
}

fn unpaired() -> Error {
    Error::Value("something is missing".to_owned())
}

/// Splits in two at `mark`, which must be there.
fn halves<'a>(text: &'a str, mark: &str) -> Result<(&'a str, &'a str)> {
    text.split_once(mark).ok_or_else(unpaired)
}

/// One line of a definition file, as far as it has been read.
struct Line<'a> {
    filename: &'a str,
    name: String,
    size: Option<Size>,
    length: i128,
    read_only: ReadOnly,
    values: Values,
    default: Option<SettingDefault>,
    placing: Option<Placing>,
}

/// Where a setting asked to be shown.
struct Placing {
    after: bool,
    beside: String,
}

impl Line<'_> {
    fn bad(&self, message: String) -> Error {
        Error::SettingsParse { message, filename: self.filename.to_owned() }
    }

    fn read(&mut self, bit: &str) -> Result<()> {
        if bit.contains("byte") || bit.contains("nibble") {
            self.read_size(bit)
        } else if bit.contains("read-only") {
            self.read_read_only(bit)
        } else if bit.contains("default") {
            self.read_default(bit)
        } else if bit.contains("display") {
            self.read_placing(bit)
        } else {
            self.read_values(bit)
        }
    }

    fn read_size(&mut self, bit: &str) -> Result<()> {
        let units = match bit.split_once(' ') {
            Some((length, units)) => {
                self.length = text::int(strip(length), 10)?;
                strip(units)
            }
            None => strip(bit),
        };
        let size = if units.contains("nibble") || units.contains("half-byte") {
            Size::Nibble
        } else if units.contains("byte") {
            Size::Byte
        } else {
            return Err(self.bad(format!(
                "Unrecognized unit \"{units}\" for setting \"{}\". Perhaps you misspelled \
                 \"byte\" or \"half-byte\"?",
                self.name
            )));
        };
        self.size = Some(size);
        if size != Size::Byte && self.length != 1 {
            return Err(self.bad(format!(
                "Invalid length \"{}\" for setting \"{}\". You should only specify a length for \
                 bytes.",
                self.length, self.name
            )));
        }
        Ok(())
    }

    fn read_read_only(&mut self, bit: &str) -> Result<()> {
        let (subject, condition) = if let Some((subject, condition)) = bit.split_once(" if ") {
            (subject, Some((condition, true)))
        } else if let Some((subject, condition)) = bit.split_once(" unless ") {
            (subject, Some((condition, false)))
        } else {
            (bit, None)
        };
        if strip(subject) != "read-only" {
            return Err(self.bad(format!("Cannot parse read-only condition \"{bit}\" for setting \"{}\"!", self.name)));
        }
        self.read_only = match condition {
            None => ReadOnly::Always,
            Some((condition, negate)) => {
                let (name, values) = self.condition(condition)?;
                ReadOnly::If(ReadOnlyCondition {
                    filename: self.filename.to_owned(),
                    setting: self.name.clone(),
                    name,
                    values,
                    negate,
                })
            }
        };
        Ok(())
    }

    /// `<setting> is <value> or <value>...`
    fn condition(&self, condition: &str) -> Result<(String, Vec<i128>)> {
        // The source's message names whatever it had got to.
        let mut reached = self.name.clone();
        let mut read = || -> Result<(String, Vec<i128>)> {
            let (name, values) = halves(condition, " is ")?;
            name.clone_into(&mut reached);
            let name = unescape(strip(name))?;
            reached.clone_from(&name);
            let values = values.split(" or ").map(hex).collect::<Result<_>>()?;
            Ok((name, values))
        };
        read().map_err(|error| {
            if error.is_value() {
                self.bad(format!(
                    "Failed to parse setting \"{reached}\", could not understand if condition \
                     \"{condition}\"."
                ))
            } else {
                error
            }
        })
    }

    fn read_default(&mut self, bit: &str) -> Result<()> {
        let Some((subject, rest)) = bit.split_once(" is ") else {
            return Err(self.bad(format!(
                "Cannot parse default for setting \"{}\"! Specify defaults like \"default is 0\".",
                self.name
            )));
        };
        if strip(subject) != "default" {
            return Err(self.bad(format!("Cannot parse default \"{bit}\" for setting \"{}\"!", self.name)));
        }
        let (value, condition) = if let Some((value, condition)) = rest.split_once(" if ") {
            (value, Some((condition, false)))
        } else if let Some((value, condition)) = rest.split_once(" unless ") {
            (value, Some((condition, true)))
        } else {
            (rest, None)
        };
        let value = strip(value);
        if value.contains("value of ") {
            return self.read_copied_default(bit, value, condition.map(|(condition, _)| condition));
        }

        let default = self.default_bytes(bit, value)?;
        let Some((condition, negate)) = condition else {
            let message = match self.default {
                None => {
                    self.default = Some(SettingDefault::Value(default.into()));
                    return Ok(());
                }
                Some(SettingDefault::If(_)) => return Err(self.mixed_defaults()),
                Some(SettingDefault::Value(_)) => {
                    format!("Cannot specify more than one default for setting \"{}\"!", self.name)
                }
            };
            return Err(self.bad(message));
        };
        self.default_rules()?;
        let (name, values) = self.condition(condition)?;
        self.default_rules()?.push(DefaultCondition { name, values, negate, default: default.into() });
        Ok(())
    }

    fn mixed_defaults(&self) -> Error {
        self.bad(format!(
            "Cannot specify an unconditional default alongside conditional defaults for setting \
             \"{}\"!",
            self.name
        ))
    }

    /// The rules so far, as long as there is no plain default.
    fn default_rules(&mut self) -> Result<&mut Vec<DefaultCondition>> {
        if matches!(self.default, Some(SettingDefault::Value(_))) {
            return Err(self.mixed_defaults());
        }
        let default = self.default.get_or_insert_with(|| {
            SettingDefault::If(DefaultConditionGroup {
                filename: self.filename.to_owned(),
                setting: self.name.clone(),
                conditions: Vec::new(),
            })
        });
        match default {
            SettingDefault::If(group) => Ok(&mut group.conditions),
            SettingDefault::Value(_) => Err(Error::logic("Logic error!")),
        }
    }

    /// `default is value of <setting> + <number>`: one rule per value.
    fn read_copied_default(&mut self, bit: &str, value: &str, condition: Option<&str>) -> Result<()> {
        // The source cuts off nine characters wherever the words stand.
        let mut name = strip(value.char_indices().nth(9).map_or("", |(at, _)| &value[at..]));
        let mut adjust = 0;
        for (sign, mark) in [(1, '+'), (-1, '-')] {
            if let Some((before, number)) = name.rsplit_once(mark) {
                match text::int(strip(number), 16) {
                    Ok(number) => {
                        adjust = sign * number;
                        name = strip(before);
                    }
                    // Then it is part of the name.
                    Err(error) if error.is_value() => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let name = unescape(name)?;
        self.default_rules()?;

        let values = match condition {
            None => None,
            Some(condition) => {
                let (other, values) = self.condition(condition)?;
                if other != name {
                    return Err(self.bad(format!(
                        "Cannot handle extracting value from \"{name}\" while being dependent on \
                         \"{other}\" for setting \"{}\"!",
                        self.name
                    )));
                }
                Some(values)
            }
        };
        let limit: i128 = match (self.size, self.length) {
            (Some(Size::Nibble), _) => 0x10,
            (Some(Size::Byte), 1) => 0x100,
            (Some(Size::Byte), 2) => 0x1_0000,
            (Some(Size::Byte), 4) => 0x1_0000_0000,
            _ => {
                return Err(
                    self.bad(format!("Cannot determine default \"{bit}\" values for setting \"{}\"!", self.name))
                );
            }
        };
        let rule = |value: i128| -> Result<DefaultCondition> {
            let default = value.checked_add(adjust).ok_or(Error::Limit("number"))?;
            Ok(DefaultCondition {
                name: name.clone(),
                values: vec![value],
                negate: false,
                default: default.rem_euclid(limit).into(),
            })
        };
        let rules: Vec<DefaultCondition> = match values {
            Some(values) => values.into_iter().map(rule).collect::<Result<_>>()?,
            None if limit > MAX_RANGE => return Err(Error::Limit("range of values")),
            None => (0..limit).map(rule).collect::<Result<_>>()?,
        };
        self.default_rules()?.extend(rules);
        Ok(())
    }

    /// Default bytes, lowest first, as one number.
    fn default_bytes(&self, bit: &str, value: &str) -> Result<i128> {
        let digits: Vec<char> = value.replace([' ', '\t'], "").chars().collect();
        let bytes = digits
            .chunks(2)
            .map(|pair| {
                let value = text::int(&pair.iter().collect::<String>(), 16)?;
                u8::try_from(value).map_err(|_| Error::Value("not a byte".to_owned()))
            })
            .collect::<Result<Vec<u8>>>()?;
        let length = match (self.size, self.length) {
            (Some(_), _) if bytes.len() == 1 => 1,
            (Some(Size::Nibble), _) | (Some(Size::Byte), 1) => 1,
            (Some(Size::Byte), 2) => 2,
            (Some(Size::Byte), 4) => 4,
            (Some(Size::Byte), length) => {
                return Err(self.bad(format!(
                    "Cannot convert default \"{bit}\" for setting \"{}\" because we don't know \
                     how to handle length \"{length}\"!",
                    self.name
                )));
            }
            (None, _) => {
                return Err(self
                    .bad(format!("Must place default \"{bit}\" after size specifier in setting \"{}\"!", self.name)));
            }
        };
        Ok(bytes.get(..length).ok_or(Error::Struct)?.iter().rev().fold(0, |value, &byte| value << 8 | i128::from(byte)))
    }

    fn read_placing(&mut self, bit: &str) -> Result<()> {
        let (after, (display, beside)) = if let Some(halves) = bit.split_once(" before ") {
            (false, halves)
        } else if let Some(halves) = bit.split_once(" after ") {
            (true, halves)
        } else {
            return Err(self.bad(format!(
                "Couldn't understand position \"{bit}\" for setting \"{}\". Perhaps you \
                 misspelled \"before\" or \"after\"?",
                self.name
            )));
        };
        let beside = unescape(strip(beside))?;
        if strip(display) != "display" {
            return Err(self.bad(format!("Couldn't understand position \"{bit}\" for setting \"{}\".", self.name)));
        }
        self.placing = Some(Placing { after, beside });
        Ok(())
    }

    fn read_values(&mut self, bit: &str) -> Result<()> {
        let digits = if self.size == Some(Size::Nibble) { 1 } else { self.length.saturating_mul(2) };
        let mut text = strip(bit);
        text = text.strip_prefix("values are ").unwrap_or(text);
        text = text.strip_prefix("value is ").unwrap_or(text);
        let in_hex = text.ends_with(" in hex");
        text = text.strip_suffix(" in hex").unwrap_or(text);
        let label = |value: i128| -> Result<String> {
            if !in_hex {
                return Ok(value.to_string());
            }
            let shown = text::hex(value);
            if digits > MAX_DIGITS {
                return Err(Error::Limit("length of a setting"));
            }
            Ok(format!("{shown:0>width$}", width = digits.max(0) as usize))
        };

        let mut read = || -> Result<()> {
            if let Some((value, label)) = text.split_once('-') {
                if text.contains(" to ") {
                    return Err(self.bad(format!(
                        "Setting \"{}\" cannot have a range for valid values that includes a \
                         dash! \"{bit}\" should be specified like \"20 to E0\".",
                        self.name
                    )));
                }
                let value = hex(value)?;
                self.values.insert(value, unescape(strip(label))?);
            } else if let Some((low, high)) = text.split_once(" to ") {
                let (low, high) = (hex(low)?, hex(high)?);
                if high.saturating_sub(low) >= MAX_RANGE {
                    return Err(Error::Limit("range of values"));
                }
                for value in low..=high {
                    self.values.insert(value, label(value)?);
                }
            } else {
                let value = text::int(strip(text), 16)?;
                self.values.insert(value, label(value)?);
            }
            Ok(())
        };
        let result = read();
        result.map_err(|error| {
            if error.is_value() {
                self.bad(format!("Failed to parse setting \"{}\", could not understand value \"{bit}\".", self.name))
            } else {
                error
            }
        })
    }

    fn finish(self, order: i128) -> Result<(Setting, Option<Placing>)> {
        let Some(size) = self.size else {
            return Err(self.bad(format!("Setting \"{}\" is missing a size specifier!", self.name)));
        };
        if self.read_only != ReadOnly::Always && self.values.is_empty() {
            return Err(self.bad(format!("Setting \"{}\" is missing any valid values and isn't read-only!", self.name)));
        }
        let setting = Setting {
            name: self.name,
            order: order.into(),
            size,
            length: self.length.into(),
            read_only: self.read_only,
            values: self.values,
            current: None,
            default: self.default,
        }
        .checked()?;
        Ok((setting, self.placing))
    }
}

/// Joins each setting's lines into one. A line without a colon belongs to
/// the setting above it.
fn joined(filename: &str, data: &str) -> Result<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    for line in text::lines(data) {
        let trimmed = strip(line);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.contains(':') {
            lines.push(line.to_owned());
            continue;
        }
        let Some(last) = lines.last_mut() else {
            return Err(Error::SettingsParse {
                message: format!(
                    "Missing setting name before size, read-only specifier, defaults or value in \
                     \"{line}\". Perhaps you forgot a colon?"
                ),
                filename: filename.to_owned(),
            });
        };
        if !strip(last).ends_with(':') {
            last.push(',');
        }
        last.push_str(line);
    }
    Ok(lines)
}

/// Moves settings that asked for a place to it. One may stand beside another
/// that is itself still waiting, so this goes around until all have found it.
fn place(filename: &str, mut settings: Vec<Setting>, mut waiting: Vec<(Placing, Setting)>) -> Result<Vec<Setting>> {
    while !waiting.is_empty() {
        let spot = waiting.iter().enumerate().find_map(|(i, (placing, _))| {
            let beside = settings.iter().position(|setting| setting.name == placing.beside)?;
            Some((i, beside + usize::from(placing.after)))
        });
        let Some((i, at)) = spot else {
            let names: Vec<String> = waiting.iter().map(|(_, setting)| format!("\"{}\"", setting.name)).collect();
            return Err(Error::SettingsParse {
                message: format!(
                    "We couldn't figure out where to place the following settings: {}. Did you \
                     accidentially create a display order loop?",
                    names.join(", ")
                ),
                filename: filename.to_owned(),
            });
        };
        let (_, setting) = waiting.remove(i);
        settings.insert(at, setting);
    }
    Ok(settings)
}

impl SettingsConfig {
    /// Reads a definition file. `filename` is only used to say where a
    /// mistake is.
    pub fn from_data(filename: &str, data: &str) -> Result<Self> {
        let mut settings = Vec::new();
        let mut waiting = Vec::new();
        for (order, line) in (0..).zip(joined(filename, data)?) {
            let line = escape(&line);
            let (name, rest) = halves(&line, ":")?;
            let mut reading = Line {
                filename,
                name: unescape(strip(name))?,
                size: None,
                length: 1,
                read_only: ReadOnly::Never,
                values: Values::default(),
                default: None,
                placing: None,
            };
            for bit in strip(rest).split(',') {
                reading.read(strip(bit))?;
            }
            match reading.finish(order)? {
                (setting, None) => settings.push(setting),
                (setting, Some(placing)) => waiting.push((placing, setting)),
            }
        }
        let settings = place(filename, settings, waiting)?;

        // Half bytes pair up in the order they are stored, not shown.
        let mut pairs = Pairs::new(filename);
        for i in in_order(&settings) {
            let setting = &settings[i];
            if setting.size == Size::Nibble {
                pairs.push(0, &setting.name);
            } else if let Some(half) = pairs.waiting_name() {
                return Err(Error::SettingsParse {
                    message: format!(
                        "The setting \"{}\" follows a lonesome half-byte setting {half}. \
                         Half-byte settings must always be in pairs!",
                        setting.name
                    ),
                    filename: filename.to_owned(),
                });
            }
        }
        pairs.finish()?;
        Ok(SettingsConfig { filename: filename.to_owned(), settings })
    }
}
