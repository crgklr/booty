//! Definition files, settings, JSON and the editor's rules.

use std::path::Path;

use booty_rom::Result;
use booty_rom::file_bytes::FileBytes;
use booty_rom::header::{Header, Region};
use booty_rom::settings::editor::{self, Page};
use booty_rom::settings::json::Json;
use booty_rom::settings::model::{
    DefaultCondition, DefaultConditionGroup, ReadOnly, ReadOnlyCondition, Setting, SettingDefault, Settings,
    SettingsConfig, Size, Values,
};
use booty_rom::settings::naomi::{DefinitionFile, NaomiSettings, SettingsManager};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::convert::{Args, bytes, from_int, from_json, hex, texts, to_int, to_json};
use crate::image::temp_file;
use crate::{Answer, wrap};

fn ints(values: &[i128]) -> Value {
    values.iter().map(|value| Value::from(value.to_string())).collect()
}

fn to_ints(values: &Value) -> Vec<i128> {
    texts(values).iter().map(|value| value.parse().unwrap()).collect()
}

fn dump_read_only(condition: &ReadOnlyCondition) -> Value {
    json!([condition.filename, condition.setting, condition.name, ints(&condition.values), condition.negate])
}

fn load_read_only(v: &Value) -> ReadOnlyCondition {
    let text = |i: usize| v[i].as_str().unwrap().to_owned();
    ReadOnlyCondition {
        filename: text(0),
        setting: text(1),
        name: text(2),
        values: to_ints(&v[3]),
        negate: v[4].as_bool().unwrap(),
    }
}

fn dump_group(group: &DefaultConditionGroup) -> Value {
    let conditions: Vec<Value> =
        group.conditions.iter().map(|c| json!([c.name, ints(&c.values), c.negate, from_int(c.default)])).collect();
    json!([group.filename, group.setting, conditions])
}

fn load_condition(v: &Value) -> DefaultCondition {
    DefaultCondition {
        name: v[0].as_str().unwrap().to_owned(),
        values: to_ints(&v[1]),
        negate: v[2].as_bool().unwrap(),
        default: to_int(&v[3]),
    }
}

fn load_group(v: &Value) -> DefaultConditionGroup {
    DefaultConditionGroup {
        filename: v[0].as_str().unwrap().to_owned(),
        setting: v[1].as_str().unwrap().to_owned(),
        conditions: v[2].as_array().unwrap().iter().map(load_condition).collect(),
    }
}

fn dump_setting(setting: &Setting) -> Value {
    json!({
        "name": setting.name,
        "order": from_int(setting.order),
        "size": setting.size.name(),
        "length": from_int(setting.length),
        "read_only": match &setting.read_only {
            ReadOnly::Always => json!(true),
            ReadOnly::Never => json!(false),
            ReadOnly::If(condition) => dump_read_only(condition),
        },
        "values": setting.values.iter().map(|(v, label)| json!([v.to_string(), label])).collect::<Vec<_>>(),
        "current": setting.current.map(from_int),
        "default": match &setting.default {
            None => Value::Null,
            Some(SettingDefault::Value(value)) => from_int(*value),
            Some(SettingDefault::If(group)) => dump_group(group),
        },
    })
}

fn load_setting(v: &Value) -> Setting {
    let mut values = Values::default();
    for entry in v["values"].as_array().unwrap() {
        values.insert(entry[0].as_str().unwrap().parse().unwrap(), entry[1].as_str().unwrap().to_owned());
    }
    Setting {
        name: v["name"].as_str().unwrap().to_owned(),
        order: to_int(&v["order"]),
        size: match v["size"].as_str().unwrap() {
            "NIBBLE" => Size::Nibble,
            _ => Size::Byte,
        },
        length: to_int(&v["length"]),
        read_only: match &v["read_only"] {
            Value::Bool(true) => ReadOnly::Always,
            Value::Bool(false) => ReadOnly::Never,
            condition => ReadOnly::If(load_read_only(condition)),
        },
        values,
        current: Some(&v["current"]).filter(|v| !v.is_null()).map(to_int),
        default: match &v["default"] {
            Value::Null => None,
            group @ Value::Array(_) => Some(SettingDefault::If(load_group(group))),
            value => Some(SettingDefault::Value(to_int(value))),
        },
    }
}

fn load_all(v: &Value) -> Vec<Setting> {
    v.as_array().unwrap().iter().map(load_setting).collect()
}

/// Text in full when short, as length and hash when long.
fn brief(text: &str) -> Value {
    if text.len() <= LONG { text.into() } else { bytes(text.as_bytes()) }
}

/// Past this many bytes, text is compared by its hash. A setting that copies
/// another can have 65,536 rules.
const LONG: usize = 20_000;

/// A setting as an answer. The rules of a long default are hashed.
fn show_setting(setting: &Setting) -> Value {
    match &setting.default {
        Some(SettingDefault::If(group)) if group.conditions.len() > 300 => {
            let mut hash = Sha1::new();
            for c in &group.conditions {
                let values: Vec<String> = c.values.iter().map(ToString::to_string).collect();
                let negate = u8::from(c.negate);
                hash.update(format!("{}|{}|{negate}|{}\n", c.name, values.join(","), from_int(c.default)));
            }
            let short = DefaultConditionGroup { conditions: Vec::new(), ..group.clone() };
            let mut out = dump_setting(&Setting { default: Some(SettingDefault::If(short)), ..setting.clone() });
            out["rules"] = json!([group.conditions.len(), hex(&hash.finalize())]);
            out
        }
        _ => dump_setting(setting),
    }
}

/// The JSON of something, left out when its text is long and hashed.
fn show_json(json: &Json) -> Value {
    let text = json.to_string();
    json!([brief(&text), if text.len() <= LONG { from_json(json) } else { Value::Null }])
}

fn dump_config(config: &SettingsConfig) -> Value {
    json!([config.filename, config.settings.iter().map(show_setting).collect::<Vec<_>>()])
}

fn dump_settings(settings: &Settings) -> Value {
    json!({
        "filename": settings.filename,
        "kind": settings.kind,
        "endian": if settings.big_endian { ">" } else { "<" },
        "settings": settings.settings.iter().map(show_setting).collect::<Vec<_>>(),
        "length": wrap(settings.length().map(Value::from)),
        "bytes": wrap(settings.to_bytes().map(|bytes| hex(&bytes))),
        "json": show_json(&settings.to_json()),
        "text": brief(&settings.to_string()),
    })
}

fn set_currents(settings: &mut Settings, edits: &Value) {
    for edit in edits.as_array().into_iter().flatten() {
        let count = settings.settings.len();
        if count > 0 {
            let at = edit[0].as_u64().unwrap() as usize % count;
            settings.settings[at].current = Some(&edit[1]).filter(|v| !v.is_null()).map(to_int);
        }
    }
}

/// A definition file, and everything that can be done with it.
pub fn config(args: &Args) -> Answer {
    let filename = args.text("filename");
    let config = if args.flag("blank") {
        SettingsConfig::blank()
    } else {
        SettingsConfig::from_data(filename, args.text("text"))?
    };
    let mut out = json!({
        "config": dump_config(&config),
        "defaults": wrap(config.defaults().map(|bytes| hex(&bytes))),
        "names": config.settings.iter().map(|setting| brief(&setting.to_string())).collect::<Vec<_>>(),
    });
    let kind = args.get("kind").as_str();
    let big = args.flag("big_endian");
    let mut reads = Vec::new();
    for read in args.list("reads") {
        let read = Args(read);
        let settings = Settings::from_config(&mut config.clone(), &read.bytes("data"), kind, big);
        reads.push(wrap(settings.map(|mut settings| {
            let first = dump_settings(&settings);
            set_currents(&mut settings, read.get("edits"));
            json!([first, dump_settings(&settings)])
        })));
    }
    out["reads"] = reads.into();
    if !args.get("json").is_null() {
        let json = to_json(args.get("json"));
        let settings = Settings::from_json(config, &json, &args.texts("context"), kind, big);
        out["from_json"] = wrap(settings.map(|settings| dump_settings(&settings)));
    }
    Ok(out)
}

pub fn setting_json(args: &Args) -> Answer {
    let setting = Setting::from_json(args.text("filename"), &to_json(args.get("json")), &args.texts("context"))?;
    Ok(json!([show_setting(&setting), setting.to_string(), from_json(&setting.to_json())]))
}

/// One call on objects given in full, as the source's own tests make them.
pub fn state(args: &Args) -> Answer {
    let settings = || load_all(args.get("settings"));
    let whole = || Settings {
        filename: args.text("filename").to_owned(),
        settings: settings(),
        kind: args.get("kind").as_str().map(str::to_owned),
        big_endian: args.flag("big_endian"),
    };
    let config = || SettingsConfig { filename: args.text("filename").to_owned(), settings: settings() };
    Ok(match args.text("fn") {
        "read_only" => load_read_only(args.get("condition")).evaluate(&settings())?.into(),
        "default" => from_int(load_group(args.get("condition")).evaluate(&settings())?),
        "defaults" => hex(&config().defaults()?),
        "to_bytes" => hex(&whole().to_bytes()?),
        "length" => whole().length()?.into(),
        "from_config" => {
            let mut config = config();
            let kind = args.get("kind").as_str();
            let read = Settings::from_config(&mut config, &args.bytes("data"), kind, args.flag("big_endian"));
            json!([wrap(read.map(|settings| dump_settings(&settings))), dump_config(&config)])
        }
        "eq_read_only" => (load_read_only(args.get("a")) == load_read_only(args.get("b"))).into(),
        "eq_condition" => (load_condition(args.get("a")) == load_condition(args.get("b"))).into(),
        "eq_group" => (load_group(args.get("a")) == load_group(args.get("b"))).into(),
        other => panic!("no such call: {other}"),
    })
}

fn dump_naomi(settings: &NaomiSettings) -> Value {
    json!({
        "serial": hex(&settings.serial),
        "system": dump_settings(&settings.system),
        "game": dump_settings(&settings.game),
        "text": wrap(settings.to_json().map(|json| show_json(&json))),
    })
}

pub fn region(value: &Value) -> Region {
    Region::ALL[value.as_u64().unwrap() as usize]
}

pub fn manager(args: &Args) -> Answer {
    let manager = match args.get("directory").as_str() {
        Some(directory) => SettingsManager::new(Path::new(directory)),
        None => SettingsManager::built_in(),
    };
    let names = |files: Result<std::collections::BTreeMap<String, DefinitionFile>>| {
        files.map(|files| files.into_keys().collect::<Value>())
    };
    let data = args.bytes("data");
    let mut settings = match args.text("fn") {
        "files" => return names(manager.files()),
        "files_for_serial" => return names(manager.files_for_serial(&data)),
        "files_for_rom" => return names(manager.files_for_rom(&Header::new(&data))),
        "files_for_eeprom" => return names(manager.files_for_eeprom(&data)),
        "from_serial" => manager.from_serial(&data)?,
        "from_rom" => manager.from_rom(&Header::new(&data), region(args.get("region")))?,
        "from_eeprom" if args.flag("file") => manager.from_eeprom_file(&FileBytes::new(temp_file(&data))?)?,
        "from_eeprom" => manager.from_eeprom(&data)?,
        "from_json" => manager.from_json(&to_json(args.get("json")), &args.texts("context"))?,
        other => panic!("no such call: {other}"),
    };
    let first = dump_naomi(&settings);
    set_currents(&mut settings.system, args.get("system_edits"));
    set_currents(&mut settings.game, args.get("game_edits"));
    if !args.get("serial").is_null() {
        settings.serial = args.bytes("serial").try_into().unwrap();
    }
    let written = manager.to_eeprom(&settings).map(|bytes| hex(&bytes));
    let back = settings.to_json().and_then(|json| manager.from_json(&json, &[])).map(|settings| dump_naomi(&settings));
    Ok(json!([first, dump_naomi(&settings), wrap(written), wrap(back)]))
}

fn dump_page(page: &Page) -> Value {
    let rows: Vec<Value> = page
        .rows()
        .iter()
        .map(|row| {
            let setting = page.setting(row);
            let labels: Vec<&str> = setting.values.iter().map(|(_, label)| label).collect();
            json!([setting.name, row.selected, row.focus, row.visible, labels])
        })
        .collect();
    json!([page.notice(), rows, page.settings().settings.iter().map(|s| s.current.map(from_int)).collect::<Vec<_>>()])
}

fn press(page: &mut Page, step: &Value) -> Result<Value> {
    match step[0].as_str().unwrap() {
        "up" => page.up(),
        "down" => page.down(),
        "left" => page.step(false)?,
        "right" => page.step(true)?,
        "click" => {
            let row = step[1].as_u64().unwrap() as usize % page.rows().len();
            page.focus(row);
        }
        "choose" => {
            let row = step[1].as_u64().unwrap() as usize % page.rows().len();
            let label = match step[2].as_u64() {
                None => "\u{0}no such label".to_owned(),
                Some(pick) => {
                    let values = &page.setting(&page.rows()[row]).values;
                    let labels: Vec<&str> = values.iter().map(|(_, label)| label).collect();
                    labels[pick as usize % labels.len()].to_owned()
                }
            };
            page.choose(row, &label)?;
        }
        other => panic!("no such key: {other}"),
    }
    Ok(dump_page(page))
}

/// Opens both pages, presses keys, and keeps or drops the result.
pub fn editor(args: &Args) -> Answer {
    let load = |key: &str| Settings {
        filename: args.text("filename").to_owned(),
        settings: load_all(args.get(key)),
        kind: None,
        big_endian: false,
    };
    let serial: [u8; 4] = args.bytes("serial").try_into().unwrap();
    let mut original = NaomiSettings::new(serial, load("system"), load("game"));
    let serial = String::from_utf8(serial.to_vec()).unwrap();
    let mut pages = Vec::new();
    let mut out = Vec::new();
    for settings in [&original.system, &original.game] {
        let page = Page::new(&serial, settings.clone())?;
        out.push(dump_page(&page));
        pages.push(page);
    }
    for step in args.list("steps") {
        let page = &mut pages[step[0].as_u64().unwrap() as usize];
        if page.notice().is_some() {
            continue;
        }
        out.push(wrap(press(page, &step[1])));
    }
    if args.flag("save") {
        let mut pages = pages.into_iter().map(Page::into_settings);
        let mut edited = original.clone();
        edited.system = pages.next().unwrap();
        edited.game = pages.next().unwrap();
        editor::save(&mut original, &edited);
    }
    out.push(json!([dump_settings(&original.system), dump_settings(&original.game)]));
    Ok(out.into())
}
