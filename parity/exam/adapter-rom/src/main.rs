//! Answers the exam's questions about game files and settings with the Rust port.
//!
//!     exam-adapter-rom questions.jsonl > port.jsonl
//!     exam-adapter-rom --image requests.jsonl      what Booty would send, read in many ways (see port_image.py)
//!
//! It only translates. What cannot be asked of the port is answered {"unsupported": why}, never guessed.

mod hash;
mod image;
mod json;

use booty_rom::binary_diff as diff;
use booty_rom::data::RomData;
use booty_rom::eeprom::{self, Eeprom};
use booty_rom::file_bytes::FileBytes;
use booty_rom::header::{Date, EepromDefaults, Executable, Header, Region, Section, Version};
use booty_rom::rom_patch::{self as patcher, Note, SettingsPatcher};
use booty_rom::settings::json::Int;
use booty_rom::settings::model::{
    self, DefaultCondition, DefaultConditionGroup, ReadOnly, ReadOnlyCondition, Setting, SettingDefault, Settings, SettingsConfig, Size, Values};
use booty_rom::settings::naomi::{NaomiSettings, SettingsManager};
use booty_rom::{Error, byte_util, generic_patch};
use serde_json::{Map, Number, Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    io::{self, BufRead, Read, Seek, SeekFrom, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
};

type OnDisk = FileBytes<fs::File>;

/// What a step can leave behind for later ones.
enum Object {
    Bytes(Vec<u8>),
    File(OnDisk),
    Header(Header),
    Eeprom(Eeprom),
    BytesPatcher(SettingsPatcher<Vec<u8>>),
    FilePatcher(SettingsPatcher<OnDisk>),
    Config(SettingsConfig),
    Settings(Settings),
    Setting(Setting),
    Manager(SettingsManager),
    Naomi(NaomiSettings),
}

pub enum Refusal {
    Err(Error),
    Skip,
    Unsupported(&'static str),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Refusal::Err(error)
    }
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        Refusal::Err(error.into())
    }
}

type Answer<T = Value> = Result<T, Refusal>;

fn unsupported<T>(why: &'static str) -> Answer<T> {
    Err(Refusal::Unsupported(why))
}

pub fn hex(data: &[u8]) -> Value {
    let mut text = String::with_capacity(data.len() * 2);
    for b in data {
        text.push(char::from_digit(u32::from(b >> 4), 16).unwrap());
        text.push(char::from_digit(u32::from(b & 15), 16).unwrap());
    }
    json!({ "b": text })
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

pub fn blob(value: &Value) -> Vec<u8> {
    let spec = &value["b"];
    if let Some(text) = spec.as_str() {
        return unhex(text);
    }
    let mut data = Vec::new();
    for part in spec.as_array().expect("bytes") {
        let n = part["n"].as_u64().unwrap_or(0) as usize;
        if let Some(text) = part["hex"].as_str() {
            data.extend(unhex(text));
        } else if let Some(fill) = part["fill"].as_u64() {
            data.resize(data.len() + n, fill as u8);
        } else if part["asset"] == "trojan" {
            data.extend_from_slice(patcher::DEFAULT_TROJAN);
        } else {
            let mut x = (part["rand"].as_i64().expect("rand") as u32).max(1);
            for _ in 0..n {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                data.push(x as u8);
            }
        }
    }
    data
}

/// The Python error, or errors, this one stands for.
fn error(error: &Error) -> Value {
    let name = match error {
        Error::Rom(_) => "NaomiRomException",
        Error::Eeprom(_) => "NaomiEEPRomException",
        Error::Patcher(_) => "NaomiSettingsPatcherException",
        Error::Diff(_) => "BinaryDiffException",
        Error::Pattern(_) | Error::Logic(_) | Error::Stale => "Exception",
        Error::SettingsParse { .. } => "SettingsParseException",
        Error::SettingsSave { .. } => "SettingsSaveException",
        Error::Json { .. } => "JSONParseException",
        Error::Value(_) | Error::Date => "ValueError",
        Error::Encoding(_) => "UnicodeDecodeError|UnicodeEncodeError",
        Error::Type(_) => "TypeError|AttributeError",
        Error::Struct => "struct.error",
        Error::Index(_) => "IndexError",
        Error::MissingName(_) => "KeyError",
        Error::Resize | Error::Unsupported => "NotImplementedError",
        Error::EmptyAssignment => "UnboundLocalError",
        Error::Limit(_) => "only in the port",
        Error::Io(error) => match error.kind() {
            io::ErrorKind::NotFound => "FileNotFoundError",
            io::ErrorKind::IsADirectory => "IsADirectoryError",
            io::ErrorKind::PermissionDenied => "io.UnsupportedOperation|PermissionError",
            _ => "OSError|ValueError|io.UnsupportedOperation",
        },
    };
    let mut value = json!({"type": name, "msg": error.to_string()});
    match error {
        Error::SettingsParse { filename, .. } | Error::SettingsSave { filename, .. } => {
            value["filename"] = filename.as_str().into();
        }
        Error::Json { context, .. } => value["context"] = context.clone().into(),
        _ => {}
    }
    value
}

fn region(name: &Value) -> Region {
    Region::ALL.into_iter().find(|r| *name == r.name()).expect("a region")
}

fn number(value: i128) -> Value {
    Number::from_i128(value).map_or(Value::Null, Value::Number)
}

fn int(value: Int) -> Value {
    if value.truth { (value.value != 0).into() } else { number(value.value) }
}

fn ints(values: &[i128]) -> Value {
    values.iter().copied().map(number).collect()
}

fn whole(value: &Value) -> Answer<i128> {
    match value {
        Value::Bool(truth) => Ok(i128::from(*truth)),
        _ => value.as_number().and_then(Number::as_i128).ok_or(Refusal::Unsupported("not a whole number of 128 bits")),
    }
}

/// A number as one of the port's smaller types.
fn fit<T: TryFrom<i128>>(value: &Value) -> Answer<T> {
    T::try_from(whole(value)?).map_err(|_| Refusal::Unsupported("the port's type cannot hold this number"))
}

fn optional(value: &Value) -> Answer<Option<i64>> {
    if value.is_null() { Ok(None) } else { fit(value).map(Some) }
}

fn text(value: &Value) -> &str {
    value.as_str().expect("text")
}

fn texts(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().map(|t| text(t).to_owned()).collect()
}

fn write_executable(executable: &Executable) -> Value {
    let sections: Value = executable.sections.iter().map(|s| json!([s.offset, s.length, s.load_address])).collect();
    json!({"entrypoint": executable.entrypoint, "sections": sections})
}

fn read_executable(value: &Value) -> Answer<Executable> {
    let mut sections = Vec::new();
    for s in value["sections"].as_array().unwrap() {
        sections.push(Section { offset: fit(&s[0])?, length: fit(&s[1])?, load_address: fit(&s[2])? });
    }
    Ok(Executable { entrypoint: fit(&value["entrypoint"])?, sections })
}

fn write_defaults(d: &EepromDefaults) -> Value {
    json!({
        "region": d.region.name(), "apply_settings": d.apply_settings, "force_vertical": d.force_vertical,
        "force_silent": d.force_silent, "chute": d.chute, "coin_setting": d.coin_setting, "coin_1_rate": d.coin_1_rate,
        "coin_2_rate": d.coin_2_rate, "credit_rate": d.credit_rate, "bonus": d.bonus, "sequences": d.sequences,
    })
}

fn read_defaults(v: &Value) -> Answer<EepromDefaults> {
    if v.is_null() {
        return unsupported("defaults cannot be None");
    }
    let truth = |key: &str| v[key].as_bool().ok_or(Refusal::Unsupported("not true or false"));
    Ok(EepromDefaults {
        region: region(&v["region"]),
        apply_settings: truth("apply_settings")?,
        force_vertical: truth("force_vertical")?,
        force_silent: truth("force_silent")?,
        chute: text(&v["chute"]).to_owned(),
        coin_setting: fit(&v["coin_setting"])?,
        coin_1_rate: fit(&v["coin_1_rate"])?,
        coin_2_rate: fit(&v["coin_2_rate"])?,
        credit_rate: fit(&v["credit_rate"])?,
        bonus: fit(&v["bonus"])?,
        sequences: texts(&v["sequences"]),
    })
}

fn write_setting(s: &Setting) -> Value {
    let read_only = match &s.read_only {
        ReadOnly::Always => true.into(),
        ReadOnly::Never => false.into(),
        ReadOnly::If(c) => json!({"name": c.name, "values": ints(&c.values), "negate": c.negate}),
    };
    let default = match &s.default {
        None => Value::Null,
        Some(SettingDefault::Value(value)) => int(*value),
        Some(SettingDefault::If(group)) => group
            .conditions
            .iter()
            .map(|c| Value::Array(vec![c.name.as_str().into(), ints(&c.values), c.negate.into(), int(c.default)]))
            .collect(),
    };
    json!({
        "name": s.name, "order": int(s.order), "size": s.size.name(), "length": int(s.length), "read_only": read_only,
        "values": s.values.iter().map(|(v, label)| Value::Array(vec![number(v), label.into()])).collect::<Value>(),
        "current": s.current.map_or(Value::Null, int), "default": default,
    })
}

fn write_settings(s: &Settings) -> Value {
    json!({
        "filename": s.filename, "type": s.kind, "endian": if s.big_endian { ">" } else { "<" },
        "settings": s.settings.iter().map(write_setting).collect::<Value>(),
    })
}

fn slice_of(s: &Value) -> Answer<(Option<i64>, Option<i64>, Option<i64>)> {
    Ok((optional(&s["start"])?, optional(&s["stop"])?, optional(&s["step"])?))
}

fn everything(file: &OnDisk) -> Answer<Vec<u8>> {
    Ok(file.slice(None, None, None)?)
}

fn contents(file: &mut fs::File) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut data)?;
    Ok(data)
}

struct Case {
    objects: HashMap<String, Object>,
    folder: PathBuf,
    made: usize,
    printed: String,
    /// Which named settings a hand-made collection holds. Python shares the objects themselves, so a value set
    /// through one collection shows in every other one.
    shared: HashMap<String, Vec<String>>,
}

/// Do the same to plain bytes or to a `FileBytes`, whichever this step names.
macro_rules! with_data {
    ($case:expr, $value:expr, |$data:ident| $do:expr) => {
        match $case.given($value) {
            Some(Object::File($data)) => $do,
            Some(Object::Bytes($data)) => $do,
            Some(_) => return unsupported("not bytes"),
            None => {
                let $data = &blob($value);
                $do
            }
        }
    };
}

macro_rules! with_patcher {
    ($object:expr, |$p:ident| $do:expr) => {
        match $object {
            Some(Object::BytesPatcher($p)) => $do,
            Some(Object::FilePatcher($p)) => $do,
            _ => return unsupported("not a patcher"),
        }
    };
}

macro_rules! find {
    ($map:expr, $name:expr, $kind:ident) => {
        match $map.get($name) {
            Some(Object::$kind(value)) => value,
            _ => return unsupported(concat!("not of the kind ", stringify!($kind))),
        }
    };
}

macro_rules! find_mut {
    ($map:expr, $name:expr, $kind:ident) => {
        match $map.get_mut($name) {
            Some(Object::$kind(value)) => value,
            _ => return unsupported(concat!("not of the kind ", stringify!($kind))),
        }
    };
}

/// A copy of either kind of image as an object, and the bytes `[:]` gives.
trait Kept: RomData {
    fn keep(self) -> Object;
    fn whole(&self) -> Answer<Vec<u8>>;
}

impl Kept for Vec<u8> {
    fn keep(self) -> Object {
        Object::Bytes(self)
    }
    fn whole(&self) -> Answer<Vec<u8>> {
        Ok(self.clone())
    }
}

impl Kept for OnDisk {
    fn keep(self) -> Object {
        Object::File(self)
    }
    fn whole(&self) -> Answer<Vec<u8>> {
        everything(self)
    }
}

fn change<D: Kept>(op: &str, s: &Value, data: &mut D) -> Answer {
    if op == "rp.change" {
        patcher::change(data, &blob(&s["value"]), fit(&s["loc"])?)?;
    } else {
        patcher::patch_bytesequence(data, fit(&s["sentinel"])?, &blob(&s["replacement"]))?;
    }
    Ok(hex(&data.whole()?))
}

fn values_of(v: &Value) -> Answer<Vec<i128>> {
    v.as_array().unwrap().iter().map(whole).collect()
}

fn rule(v: &Value) -> Answer<DefaultCondition> {
    Ok(DefaultCondition {
        name: text(&v[0]).to_owned(),
        values: values_of(&v[1])?,
        negate: v[2] == true,
        default: whole(&v[3])?.into(),
    })
}

fn equal(s: &Value) -> Answer {
    fn both<T: PartialEq>(s: &Value, read: impl Fn(&Value) -> Answer<T>) -> Answer {
        let (a, b) = (read(&s["a"])?, read(&s["b"])?);
        let b = if s["same"] == true { &a } else { &b };
        Ok(json!([a == *b, a != *b]))
    }
    if s["kind"] != s["other"] {
        return unsupported("different types do not compare");
    }
    match text(&s["kind"]) {
        "readonly" => both(s, |v| {
            Ok(ReadOnlyCondition {
                filename: text(&v[0]).to_owned(),
                setting: text(&v[1]).to_owned(),
                name: text(&v[2]).to_owned(),
                values: values_of(&v[3])?,
                negate: v[4] == true,
            })
        }),
        "default" => both(s, rule),
        _ => both(s, |v| {
            Ok(DefaultConditionGroup {
                filename: text(&v[0]).to_owned(),
                setting: text(&v[1]).to_owned(),
                conditions: v[2].as_array().unwrap().iter().map(rule).collect::<Answer<_>>()?,
            })
        }),
    }
}

impl Case {
    fn given(&self, value: &Value) -> Option<&Object> {
        value["h"].as_str().map(|name| &self.objects[name])
    }

    fn bytes(&self, value: &Value) -> Answer<Vec<u8>> {
        with_data!(self, value, |d| d.whole())
    }

    fn keep(&mut self, s: &Value, object: Object) -> Answer {
        let shown = if let Object::Bytes(b) = &object { hex(b) } else { Value::Null };
        self.objects.insert(text(&s["as"]).to_owned(), object);
        Ok(shown)
    }

    fn file(&mut self, data: &[u8], read_only: bool) -> io::Result<fs::File> {
        self.made += 1;
        let path = self.folder.join(format!("f{}", self.made));
        fs::write(&path, data)?;
        let file = fs::File::options().read(true).write(!read_only).open(&path)?;
        fs::remove_file(path)?;
        Ok(file)
    }

    /// Something this step needs was never made.
    fn missing(&self, step: &Value) -> bool {
        let unknown = |v: &Value| v.as_str().is_some_and(|name| !self.objects.contains_key(name));
        ["h", "header", "config", "rom", "settings"].iter().any(|k| unknown(&step[*k]))
            || step["settings"].as_array().into_iter().flatten().any(unknown)
            || step.as_object().unwrap().values().any(|v| v.is_object() && unknown(&v["h"]))
    }

    fn run(&mut self, steps: &[Value]) -> Vec<Value> {
        steps
            .iter()
            .map(|step| {
                let answer = if self.missing(step) { Err(Refusal::Skip) } else { self.step(step) };
                let mut r = Map::new();
                match answer {
                    Ok(value) => r.insert("ok".into(), value),
                    Err(Refusal::Err(e)) => r.insert("err".into(), error(&e)),
                    Err(Refusal::Skip) => r.insert("skipped".into(), true.into()),
                    Err(Refusal::Unsupported(why)) => r.insert("unsupported".into(), why.into()),
                };
                let printed = std::mem::take(&mut self.printed);
                if !printed.is_empty() {
                    r.insert("out".into(), printed.into());
                }
                Value::Object(r)
            })
            .collect()
    }

    fn step(&mut self, s: &Value) -> Answer {
        let op = text(&s["op"]);
        match op.split_once('.').map_or(op, |(group, _)| group) {
            "fb" | "len" | "get" | "slice" | "all" | "sha256" | "keep" => self.files(op, s),
            "diff" | "bytes" => self.diffs(op, s),
            "rom" => self.header(op, s),
            "ee" => self.eeprom(op, s),
            "gp" | "rp" | "sp" => self.patches(op, s),
            "sc" | "st" | "setting" | "mg" | "dump" => self.settings(op, s),
            "cond" => equal(s),
            "constants" => Ok(match text(&s["of"]) {
                "arcadeutils.binary" => json!([["CHUNK_SIZE", diff::CHUNK_SIZE]]),
                "arcadeutils.filebytes" => json!([["IO_SIZE", booty_rom::file_bytes::BLOCK]]),
                "naomi.rom" => json!([["HEADER_LENGTH", Header::LENGTH]]),
                "naomi.rom_patch" => {
                    type P = SettingsPatcher<Vec<u8>>;
                    json!([
                        ["EEPROM_SIZE", P::EEPROM_SIZE],
                        ["MAX_TROJAN_SIZE", P::MAX_TROJAN_SIZE],
                        ["SRAM_LOCATION", P::SRAM_LOCATION],
                        ["SRAM_SIZE", P::SRAM_SIZE]
                    ])
                }
                _ => return unsupported("another crate"),
            }),
            "nd" => unsupported("the netdimm crate"),
            _ => unsupported("no such thing in the port"),
        }
    }

    fn files(&mut self, op: &str, s: &Value) -> Answer {
        let name = s["h"].as_str().unwrap_or_default();
        match op {
            "fb.new" => {
                let file = self.file(&blob(&s["data"]), s["mode"] == "rb")?;
                return self.keep(s, Object::File(FileBytes::new(file)?));
            }
            "fb.open" => {
                let folder = env::var("BOOTY_TEST_ROMS").expect("BOOTY_TEST_ROMS");
                let file = fs::File::open(PathBuf::from(folder).join(text(&s["game"])))?;
                return self.keep(s, Object::File(FileBytes::new(file)?));
            }
            "keep" => return self.keep(s, Object::Bytes(blob(&s["data"]))),
            "get" => {
                let at = fit(&s["i"])?;
                return Ok(match &self.objects[name] {
                    Object::File(f) => f.at(at)?,
                    Object::Eeprom(e) => e.get(at)?,
                    _ => return unsupported("the port has no index here"),
                }
                .into());
            }
            "slice" => {
                let (start, stop, step) = slice_of(s)?;
                return Ok(hex(&match &self.objects[name] {
                    Object::File(f) => f.slice(start, stop, step)?,
                    Object::Eeprom(e) => e.slice(start, stop, step)?,
                    _ => return unsupported("the port has no slice here"),
                }));
            }
            "len" | "all" => {
                if let Object::Bytes(b) = &self.objects[name] {
                    return Ok(if op == "len" { b.len().into() } else { hex(b) });
                }
            }
            _ => {}
        }
        let more = if s["data"].is_object() { self.bytes(&s["data"])? } else { Vec::new() };
        let over = self.file(&if s["over"].is_object() { blob(&s["over"]) } else { Vec::new() }, false)?;
        let needle = if s["search"].is_object() { self.bytes(&s["search"])? } else { Vec::new() };
        let f = find_mut!(self.objects, name, File);
        Ok(match op {
            "len" => f.len()?.into(),
            "all" => hex(&everything(f)?),
            "sha256" => {
                let mut sum = hash::Sha256::new();
                let length = f.len()? as i64;
                for at in (0..length).step_by(0x8000) {
                    sum.add(&f.slice(Some(at), Some(at + 0x8000), None)?);
                }
                sum.finish().into()
            }
            "fb.set" => {
                f.set_at(fit(&s["i"])?, fit(&s["value"])?)?;
                Value::Null
            }
            "fb.setslice" => {
                let (start, stop, step) = slice_of(s)?;
                f.set_slice(start, stop, step, &blob(&s["value"]))?;
                Value::Null
            }
            "fb.append" => {
                f.append(&more)?;
                Value::Null
            }
            "fb.truncate" => {
                f.truncate(fit(&s["size"])?)?;
                Value::Null
            }
            "fb.clone" => {
                let copy = f.clone();
                return self.keep(s, Object::File(copy));
            }
            "fb.add" => {
                let longer = f.plus(&more)?;
                return self.keep(s, Object::File(longer));
            }
            "fb.search" => {
                f.search(&needle, optional(&s["start"])?, optional(&s["end"])?)?.map_or(Value::Null, Value::from)
            }
            "fb.write" => {
                f.write_back()?;
                Value::Null
            }
            "fb.write_new" => {
                let mut over = over;
                f.write_to(&mut over)?;
                hex(&contents(&mut over)?)
            }
            "fb.file" => hex(&f.with_handle(contents)?),
            _ => return unsupported("no such thing in the port"),
        })
    }

    fn diffs(&mut self, op: &str, s: &Value) -> Answer {
        let lines = || texts(&s["lines"]);
        let flag = |key: &str| s[key].as_bool().unwrap_or(false);
        let (reverse, ignore) = (flag("reverse"), flag("ignore_size_differences"));
        Ok(match op {
            "diff.diff" => with_data!(self, &s["a"], |a| with_data!(self, &s["b"], |b| diff::diff(a, b)?)).into(),
            "diff.size" => diff::size(&lines())?.map_or(Value::Null, number),
            "diff.description" => diff::description(&lines()).into(),
            "diff.needed_amount" => number(diff::needed_amount(&lines())?),
            "diff.patch" => {
                hex(&with_data!(self, &s["data"], |d| diff::patch(d, &lines(), reverse, ignore)?.whole()?))
            }
            "diff.patch.keep" => {
                let kept = with_data!(self, &s["data"], |d| diff::patch(d, &lines(), reverse, ignore)?.keep());
                return self.keep(s, kept);
            }
            "diff.can_patch" => {
                let why = with_data!(self, &s["data"], |d| diff::cannot_patch(d, &lines(), reverse, ignore)?);
                json!([why.is_none(), why.unwrap_or_default()])
            }
            "bytes.byteswap" => hex(&byte_util::byteswap(&blob(&s["data"]))?),
            "bytes.wordswap" => hex(&byte_util::wordswap(&blob(&s["data"]))?),
            "bytes.split16bithalves" | "bytes.split8bithalves" => {
                let data = blob(&s["data"]);
                let (a, b) = if op.contains("16") {
                    byte_util::split_16bit_halves(&data)
                } else {
                    byte_util::split_8bit_halves(&data)
                };
                json!([hex(&a), hex(&b)])
            }
            "bytes.combine16bithalves" => hex(&byte_util::combine_16bit_halves(&blob(&s["upper"]), &blob(&s["lower"]))),
            "bytes.combine8bithalves" => hex(&byte_util::combine_8bit_halves(&blob(&s["upper"]), &blob(&s["lower"]))?),
            _ => return unsupported("no such thing in the port"),
        })
    }

    fn header(&mut self, op: &str, s: &Value) -> Answer {
        match op {
            "rom.new" => {
                let header = with_data!(self, &s["data"], |d| Header::of(d)?);
                return self.keep(s, Object::Header(header));
            }
            "rom.default" => return self.keep(s, Object::Header(Header::default())),
            _ => {}
        }
        let h = find_mut!(self.objects, text(&s["h"]), Header);
        let (field, v) = (s["field"].as_str().unwrap_or_default(), &s["value"]);
        let pairs = |all: BTreeMap<Region, Value>| -> Value { all.into_iter().map(|(r, v)| json!([r.name(), v])).collect() };
        let numbers = || v.as_array().unwrap().iter().map(fit).collect::<Answer<Vec<i64>>>();
        Ok(match (op, field) {
            ("rom.valid", _) => h.valid().into(),
            ("rom.data", _) => hex(h.data()),
            ("rom.get", "version") => h.version()?.name().into(),
            ("rom.get", "publisher") => h.publisher()?.into(),
            ("rom.get", "names") => pairs(h.names()?.into_iter().map(|(r, n)| (r, n.into())).collect()),
            ("rom.get", "sequencetexts") => h.sequence_texts()?.into(),
            ("rom.get", "defaults") => pairs(h.defaults()?.iter().map(|(r, d)| (*r, write_defaults(d))).collect()),
            ("rom.get", "date") => {
                let date = h.date()?;
                json!([date.year(), date.month(), date.day()])
            }
            ("rom.get", "serial") => hex(&h.serial()?),
            ("rom.get", "regions") => h.regions()?.iter().map(|r| r.name()).collect(),
            ("rom.get", "players") => h.players()?.into(),
            ("rom.get", "frequencies") => h.frequencies()?.into(),
            ("rom.get", "orientations") => h.orientations()?.into(),
            ("rom.get", "servicetype") => h.service_type()?.into(),
            ("rom.get", "main_executable") => write_executable(&h.main_executable()?),
            ("rom.get", "test_executable") => write_executable(&h.test_executable()?),
            ("rom.repr", "main_executable") => h.main_executable()?.to_string().into(),
            ("rom.repr", "test_executable") => h.test_executable()?.to_string().into(),
            // The dictionary around them is Python's; the port writes each entry.
            ("rom.repr", "defaults") => {
                let all: Vec<String> =
                    h.defaults()?.iter().map(|(r, d)| format!("<{r}: {}>: {d}", *r as u8)).collect();
                format!("{{{}}}", all.join(", ")).into()
            }
            ("rom.set", _) => {
                match field {
                    "version" => match Version::ALL.into_iter().find(|version| *v == version.name()) {
                        Some(version) => h.set_version(version)?,
                        None => return unsupported("a version there is not"),
                    },
                    "publisher" => h.set_publisher(text(v))?,
                    "names" => {
                        let names = v.as_array().unwrap().iter().map(|p| (region(&p[0]), text(&p[1]).to_owned()));
                        h.set_names(&names.collect())?;
                    }
                    "sequencetexts" => h.set_sequence_texts(&texts(v))?,
                    "defaults" => {
                        let mut all = Vec::new();
                        for pair in v.as_array().unwrap() {
                            all.push((region(&pair[0]), read_defaults(&pair[1])?));
                        }
                        h.set_defaults(&all)?;
                    }
                    "date" => h.set_date(Date::new(fit(&v[0])?, fit(&v[1])?, fit(&v[2])?)?)?,
                    "serial" => h.set_serial(&blob(v))?,
                    "regions" => h.set_regions(&v.as_array().unwrap().iter().map(region).collect::<Vec<_>>())?,
                    "players" => h.set_players(&numbers()?)?,
                    "frequencies" => h.set_frequencies(&numbers()?)?,
                    "orientations" => h.set_orientations(&v.as_array().unwrap().iter().map(text).collect::<Vec<_>>())?,
                    "servicetype" => h.set_service_type(text(v))?,
                    "main_executable" => h.set_main_executable(&read_executable(v)?)?,
                    "test_executable" => h.set_test_executable(&read_executable(v)?)?,
                    _ => return unsupported("no such field"),
                }
                Value::Null
            }
            _ => return unsupported("no such thing in the port"),
        })
    }

    fn eeprom(&mut self, op: &str, s: &Value) -> Answer {
        match op {
            "ee.new" => {
                let made = match self.given(&s["data"]) {
                    Some(Object::File(file)) => Eeprom::load(file)?,
                    Some(Object::Bytes(data)) => Eeprom::new(data)?,
                    Some(_) => return unsupported("not bytes"),
                    None => Eeprom::new(&blob(&s["data"]))?,
                };
                return self.keep(s, Object::Eeprom(made));
            }
            "ee.default" => {
                let system = if s["system_defaults"].is_null() { None } else { Some(read_defaults(&s["system_defaults"])?) };
                let game = if s["game_defaults"].is_null() { None } else { Some(blob(&s["game_defaults"])) };
                let made = Eeprom::default_for(&blob(&s["serial"]), system.as_ref(), game.as_deref())?;
                return self.keep(s, Object::Eeprom(made));
            }
            "ee.crc" => return Ok(hex(&eeprom::crc(&blob(&s["data"])))),
            "ee.validate" => {
                let serial = if s["serial"].is_null() {
                    None
                } else {
                    let serial = blob(&s["serial"]).try_into();
                    Some(serial.map_err(|_| Refusal::Unsupported("a serial is four bytes"))?)
                };
                return Ok(eeprom::validate(&self.bytes(&s["data"])?, serial).into());
            }
            _ => {}
        }
        let e = find_mut!(self.objects, text(&s["h"]), Eeprom);
        let v = &s["value"];
        let cell = || if v.is_object() { unsupported("one place holds one number") } else { fit(v) };
        match op {
            "ee.data" => return Ok(hex(&e.data())),
            "ee.serial" => return Ok(hex(&e.serial())),
            "ee.length" => return Ok(e.length().into()),
            "ee.set_length" => e.set_length(fit(v)?)?,
            "ee.set" => e.set(fit(&s["i"])?, cell()?)?,
            "ee.setslice" => {
                let (start, stop, step) = slice_of(s)?;
                e.set_slice(start, stop, step, &blob(v))?;
            }
            "ee.section" => {
                let system = s["section"] == "system";
                if s["act"] == "assign" {
                    if system { e.set_system(&blob(v))? } else { e.set_game(&blob(v))? }
                    return Ok(Value::Null);
                }
                let part = if system { e.system() } else { e.game() };
                match text(&s["act"]) {
                    "valid" => return Ok(part.valid(e).into()),
                    "name" => return Ok(part.name().into()),
                    "data" => return Ok(hex(&part.data(e))),
                    "set_data" => part.set_data(e, &blob(v))?,
                    "get" => return Ok(part.get(e, fit(&s["i"])?)?.into()),
                    "slice" => {
                        let (start, stop, step) = slice_of(s)?;
                        return Ok(hex(&part.slice(e, start, stop, step)?));
                    }
                    "set" => part.set(e, fit(&s["i"])?, cell()?)?,
                    "setslice" => {
                        let (start, stop, step) = slice_of(s)?;
                        part.set_slice(e, start, stop, step, &blob(v))?;
                    }
                    _ => return unsupported("no such thing in the port"),
                }
            }
            _ => return unsupported("no such thing in the port"),
        }
        Ok(Value::Null)
    }

    fn patches(&mut self, op: &str, s: &Value) -> Answer {
        let verbose = s["verbose"].as_bool().unwrap_or(false);
        let mut lines = String::new();
        let mut notes = |note: Note| {
            if verbose {
                lines += &format!("{note}\n");
            }
        };
        let answer = (|| -> Answer {
            Ok(match op {
                "gp.force_freeplay" => {
                    hex(&with_data!(self, &s["data"], |d| generic_patch::force_freeplay(d)?.whole()?))
                }
                "gp.force_no_attract_sound" => {
                    hex(&with_data!(self, &s["data"], |d| generic_patch::force_no_attract_sound(d)?.whole()?))
                }
                "gp.patch_rom" => {
                    let (search, replace) = (blob(&s["search"]), blob(&s["replace"]));
                    match with_data!(self, &s["data"], |d| generic_patch::exam_patch(d, &search, &replace)?
                        .map(|done| done.whole())
                        .transpose()?)
                    {
                        Some(done) => hex(&done),
                        None => return Err(Error::Pattern("nothing patched").into()),
                    }
                }
                "gp.force_freeplay.keep" => {
                    let kept = with_data!(self, &s["data"], |d| generic_patch::force_freeplay(d)?.keep());
                    return self.keep(s, kept);
                }
                "gp.force_no_attract_sound.keep" => {
                    let kept = with_data!(self, &s["data"], |d| generic_patch::force_no_attract_sound(d)?.keep());
                    return self.keep(s, kept);
                }
                "rp.get_default_trojan" => hex(patcher::DEFAULT_TROJAN),
                "rp.get_config" => {
                    let (start, end) = (optional(&s["start"])?, optional(&s["end"])?);
                    let c = with_data!(self, &s["data"], |d| patcher::get_config(d, start, end)?);
                    json!([c.original_start, c.trojan_start, c.debug, [c.date.0, c.date.1, c.date.2]])
                }
                "rp.change" | "rp.patch_bytesequence" => {
                    // The original too changes a `FileBytes` in place, and makes new bytes of plain ones.
                    match s["data"]["h"].as_str().map(|name| self.objects.get_mut(name).unwrap()) {
                        Some(Object::File(d)) => change(op, s, d)?,
                        Some(Object::Bytes(d)) => change(op, s, &mut d.clone())?,
                        Some(_) => return unsupported("not bytes"),
                        None => change(op, s, &mut blob(&s["data"]))?,
                    }
                }
                "rp.add_or_update_section" | "rp.add_or_update_trojan" => {
                    let mut header = match s["header"].as_str() {
                        Some(name) => Some(find!(self.objects, name, Header).clone()),
                        None => None,
                    };
                    let done = with_data!(self, &s["data"], |d| if op == "rp.add_or_update_section" {
                        let (at, new) = (fit(&s["location"])?, blob(&s["section"]));
                        patcher::add_or_update_section(d, at, &new, header.as_mut(), &mut notes).map(|d| d.whole())
                    } else {
                        let trojan = blob(&s["trojan"]);
                        let chunk = if s["datachunk"].is_null() { Vec::new() } else { blob(&s["datachunk"]) };
                        let (debug, options) = (fit(&s["debug"])?, fit(&s["options"])?);
                        patcher::add_or_update_trojan(d, &trojan, debug, options, &chunk, header.as_mut(), &mut notes)
                            .map(|d| d.whole())
                    });
                    // The caller's header is changed in place, whatever came of it.
                    if let (Some(name), Some(header)) = (s["header"].as_str(), header) {
                        self.objects.insert(name.to_owned(), Object::Header(header));
                    }
                    hex(&done??)
                }
                "sp.new" => {
                    let trojan = if s["trojan"].is_null() { None } else { Some(blob(&s["trojan"])) };
                    let made = match self.given(&s["rom"]) {
                        Some(Object::File(d)) => Object::FilePatcher(SettingsPatcher::new(d, trojan.as_deref())?),
                        Some(Object::Bytes(d)) => Object::BytesPatcher(SettingsPatcher::new(d, trojan.as_deref())?),
                        Some(_) => return unsupported("not bytes"),
                        None => Object::BytesPatcher(SettingsPatcher::new(&blob(&s["rom"]), trojan.as_deref())?),
                    };
                    return self.keep(s, made);
                }
                "sp.data.keep" => {
                    let kept = with_patcher!(self.objects.get(text(&s["h"])), |p| p.data().clone().keep());
                    return self.keep(s, kept);
                }
                _ => with_patcher!(self.objects.get_mut(text(&s["h"])), |p| match op {
                    "sp.data" => hex(&p.data().whole()?),
                    "sp.header" => hex(p.rom()?.data()),
                    "sp.serial" => hex(&p.serial()?),
                    "sp.has_eeprom" => p.has_eeprom()?.into(),
                    "sp.has_sram" => p.has_sram()?.into(),
                    "sp.eeprom_info" => p.eeprom_info()?.map_or(Value::Null, |i| {
                        json!({"debug": i.enable_debugging, "date": [i.date.0, i.date.1, i.date.2]})
                    }),
                    "sp.get_eeprom" => p.get_eeprom()?.map_or(Value::Null, |d| hex(&d)),
                    "sp.get_sram" => p.get_sram()?.map_or(Value::Null, |d| hex(&d)),
                    "sp.put_eeprom" => {
                        let debugging = s["enable_debugging"].as_bool().unwrap_or(false);
                        p.put_eeprom(&blob(&s["eeprom"]), debugging, &mut notes)?;
                        Value::Null
                    }
                    "sp.put_sram" => {
                        p.put_sram(&blob(&s["sram"]), &mut notes)?;
                        Value::Null
                    }
                    _ => return unsupported("no such thing in the port"),
                }),
            })
        })();
        self.printed = lines;
        answer
    }

    fn settings(&mut self, op: &str, s: &Value) -> Answer {
        let big = s["big_endian"].as_bool().unwrap_or(false);
        let context = texts(&s["context"]);
        let read_json = || json::loads(text(&s["json"])).map_err(Refusal::Unsupported);
        let all = || -> Answer<Vec<Setting>> {
            let names = s["settings"].as_array().unwrap();
            names.iter().map(|name| Ok(find!(self.objects, text(name), Setting).clone())).collect()
        };
        let made = match op {
            "dump" => {
                return Ok(match &self.objects[text(&s["h"])] {
                    Object::Setting(x) => write_setting(x),
                    Object::Settings(x) => write_settings(x),
                    Object::Config(x) => {
                        json!({"filename": x.filename, "settings": x.settings.iter().map(write_setting).collect::<Value>()})
                    }
                    Object::Naomi(x) => {
                        json!({"serial": hex(&x.serial), "system": write_settings(&x.system), "game": write_settings(&x.game)})
                    }
                    _ => return unsupported("not settings"),
                });
            }
            "sc.from_data" => Object::Config(SettingsConfig::from_data(text(&s["filename"]), text(&s["data"]))?),
            "sc.blank" => Object::Config(SettingsConfig::blank()),
            "sc.defaults" => return Ok(hex(&find!(self.objects, text(&s["h"]), Config).defaults()?)),
            "sc.of" => Object::Config(SettingsConfig { filename: text(&s["filename"]).to_owned(), settings: all()? }),
            "st.of" => Object::Settings(Settings {
                filename: text(&s["filename"]).to_owned(),
                settings: all()?,
                kind: s["type"].as_str().map(str::to_owned),
                big_endian: big,
            }),
            "st.from_config" => {
                let mut config = find!(self.objects, text(&s["config"]), Config).clone();
                let read = Settings::from_config(&mut config, &blob(&s["data"]), s["type"].as_str(), big);
                self.objects.insert(text(&s["config"]).to_owned(), Object::Config(config));
                Object::Settings(read?)
            }
            "st.from_json" => {
                let config = find!(self.objects, text(&s["config"]), Config).clone();
                Object::Settings(Settings::from_json(config, &read_json()?, &context, s["type"].as_str(), big)?)
            }
            "st.length" => return Ok(find!(self.objects, text(&s["h"]), Settings).length()?.into()),
            "st.to_bytes" => return Ok(hex(&find!(self.objects, text(&s["h"]), Settings).to_bytes()?)),
            "st.str" => {
                return Ok(match &self.objects[text(&s["h"])] {
                    Object::Setting(x) => x.to_string(),
                    Object::Settings(x) => x.to_string(),
                    Object::Naomi(x) => x.to_json()?.to_string(),
                    _ => return unsupported("not settings"),
                }
                .into());
            }
            "st.set" | "st.set_current" => {
                let settings = match self.objects.get_mut(text(&s["h"])) {
                    Some(Object::Settings(x)) => x,
                    Some(Object::Naomi(x)) if s["section"] == "system" => &mut x.system,
                    Some(Object::Naomi(x)) => &mut x.game,
                    _ => return unsupported("not settings"),
                };
                let at = s["index"].as_u64().unwrap() as usize;
                let value = if s["value"].is_null() { None } else { Some(whole(&s["value"])?.into()) };
                settings.settings.get_mut(at).ok_or(Refusal::Skip)?.current = value;
                if let Some(name) = self.shared.get(text(&s["h"])).map(|names| names[at].clone()) {
                    self.share(&name, value);
                }
                return Ok(Value::Null);
            }
            "setting.from_json" => Object::Setting(Setting::from_json(text(&s["filename"]), &read_json()?, &context)?),
            "setting.new" => {
                let mut values = Values::default();
                for pair in s["values"].as_array().unwrap() {
                    values.insert(whole(&pair[0])?, text(&pair[1]).to_owned());
                }
                let maybe = |v: &Value| if v.is_null() { Ok(None) } else { whole(v).map(|v| Some(Int::from(v))) };
                Object::Setting(model::exam_checked(Setting {
                    name: text(&s["name"]).to_owned(),
                    order: whole(&s["order"])?.into(),
                    size: match text(&s["size"]) {
                        "BYTE" => Size::Byte,
                        "NIBBLE" => Size::Nibble,
                        _ => return unsupported("the port has no unknown size"),
                    },
                    length: whole(&s["length"])?.into(),
                    read_only: if s["read_only"] == true { ReadOnly::Always } else { ReadOnly::Never },
                    values,
                    current: maybe(&s["current"])?,
                    default: maybe(&s["default"])?.map(SettingDefault::Value),
                })?)
            }
            "mg.new" => {
                if s["files"] == "builtin" {
                    Object::Manager(SettingsManager::built_in())
                } else {
                    self.made += 1;
                    let folder = self.folder.join(format!("d{}", self.made));
                    fs::create_dir(&folder)?;
                    for pair in s["files"].as_array().unwrap() {
                        fs::write(folder.join(text(&pair[0])), blob(&pair[1]))?;
                    }
                    for name in texts(&s["folders"]) {
                        fs::create_dir(folder.join(name))?;
                    }
                    Object::Manager(SettingsManager::new(&folder))
                }
            }
            _ => {
                let m = find!(self.objects, text(&s["h"]), Manager);
                let names = |files: BTreeMap<String, _>| Value::from(files.into_keys().collect::<Vec<String>>());
                match op {
                    "mg.files" => return Ok(names(m.files()?)),
                    "mg.files_for_serial" => return Ok(names(m.files_for_serial(&blob(&s["serial"]))?)),
                    "mg.files_for_rom" => {
                        return Ok(names(m.files_for_rom(find!(self.objects, text(&s["rom"]), Header))?));
                    }
                    "mg.files_for_eeprom" => return Ok(names(m.files_for_eeprom(&self.bytes(&s["data"])?)?)),
                    "mg.to_eeprom" => {
                        return Ok(hex(&m.to_eeprom(find!(self.objects, text(&s["settings"]), Naomi))?));
                    }
                    "mg.from_serial" => Object::Naomi(m.from_serial(&blob(&s["serial"]))?),
                    "mg.from_rom" => {
                        Object::Naomi(m.from_rom(find!(self.objects, text(&s["rom"]), Header), region(&s["region"]))?)
                    }
                    "mg.from_eeprom" => Object::Naomi(match self.given(&s["data"]) {
                        Some(Object::File(file)) => m.from_eeprom_file(file)?,
                        _ => m.from_eeprom(&self.bytes(&s["data"])?)?,
                    }),
                    "mg.from_json" => Object::Naomi(m.from_json(&read_json()?, &context)?),
                    _ => return unsupported("no such thing in the port"),
                }
            }
        };
        let name = text(&s["as"]);
        self.shared.remove(name);
        if matches!(op, "st.of" | "sc.of") {
            self.shared.insert(name.to_owned(), texts(&s["settings"]));
        }
        self.keep(s, made)
    }

    fn share(&mut self, name: &str, value: Option<Int>) {
        if let Some(Object::Setting(setting)) = self.objects.get_mut(name) {
            setting.current = value;
        }
        for (holder, names) in &self.shared {
            let settings = match self.objects.get_mut(holder) {
                Some(Object::Settings(x)) => &mut x.settings,
                Some(Object::Config(x)) => &mut x.settings,
                _ => continue,
            };
            for (setting, _) in settings.iter_mut().zip(names).filter(|(_, known)| *known == name) {
                setting.current = value;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args[1] == "--image" {
        return image::run(&args[2]);
    }
    let base = env::temp_dir().join(format!("exam-rom-{}", std::process::id()));
    std::panic::set_hook(Box::new(|info| eprintln!("{info}")));
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::BufReader::new(fs::File::open(&args[1]).unwrap()).lines() {
        let line = line.unwrap();
        let question: Value = match serde_json::from_str(&line) {
            Ok(question) => question,
            Err(why) => {
                eprintln!("left out: {why}: {}", line.chars().take(120).collect::<String>());
                continue;
            }
        };
        let id = text(&question["id"]);
        if id.starts_with("netdimm") || question["net"].is_array() {
            continue;
        }
        let folder = base.join("case");
        fs::create_dir_all(&folder).unwrap();
        let mut case = Case { objects: HashMap::new(), folder: folder.clone(), made: 0, printed: String::new(), shared: HashMap::new() };
        let steps = question["steps"].as_array().unwrap();
        let results = match catch_unwind(AssertUnwindSafe(|| case.run(steps))) {
            Ok(results) => json!(results),
            Err(_) => json!([{"panic": true}]),
        };
        writeln!(out, "{}", json!({"id": id, "results": results})).unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }
    out.flush().unwrap();
    let _ = fs::remove_dir_all(base);
}
