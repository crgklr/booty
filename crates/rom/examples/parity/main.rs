//! The Rust side of the parity judge (parity/rom). Reads one request per
//! line and answers each with what the port did: a value, or an error.
#![allow(clippy::unwrap_used)]

mod convert;
mod image;
mod settings;

use std::io::{self, BufRead, Write};

use booty_rom::Error;
use convert::{Args, bytes, hex};
use serde_json::{Value, json};

pub type Answer = Result<Value, Error>;

/// The kinds of error the judge tells apart, with what each says.
pub fn error(error: &Error) -> Value {
    let message = Value::from(error.to_string());
    match error {
        Error::Rom(_) => json!(["rom", message]),
        Error::Eeprom(_) => json!(["eeprom", message]),
        Error::Patcher(_) => json!(["patcher", message]),
        Error::Diff(_) => json!(["diff", message]),
        Error::Pattern(_) | Error::Logic(_) | Error::Stale => json!(["exception", message]),
        Error::SettingsParse { filename, .. } => json!(["parse", message, filename]),
        Error::SettingsSave { filename, .. } => json!(["save", message, filename]),
        Error::Json { context, .. } => json!(["json", message, context]),
        Error::Resize | Error::Unsupported => json!(["unsupported", message]),
        Error::Value(_) | Error::Date => json!(["value"]),
        Error::Encoding(_) => json!(["encoding"]),
        Error::Type(_) => json!(["type"]),
        Error::Struct => json!(["struct"]),
        // The one message of this kind that the source words itself.
        Error::Index("FileBytes index") => json!(["lookup", message]),
        Error::Index(_) | Error::MissingName(_) => json!(["lookup"]),
        Error::EmptyAssignment => json!(["unbound"]),
        Error::Limit(_) => json!(["limit"]),
        Error::Io(_) => json!(["io"]),
    }
}

pub fn wrap(answer: Answer) -> Value {
    match answer {
        Ok(value) => json!({ "ok": value }),
        Err(cause) => json!({ "err": error(&cause) }),
    }
}

fn util(args: &Args) -> Answer {
    use booty_rom::byte_util as util;
    let (a, b) = (args.bytes("a"), args.bytes("b"));
    Ok(match args.text("fn") {
        "byteswap" => hex(&util::byteswap(&a)?),
        "wordswap" => hex(&util::wordswap(&a)?),
        "combine16bithalves" => hex(&util::combine_16bit_halves(&a, &b)),
        "split16bithalves" => {
            let (upper, lower) = util::split_16bit_halves(&a);
            json!([hex(&upper), hex(&lower)])
        }
        "combine8bithalves" => hex(&util::combine_8bit_halves(&a, &b)?),
        "split8bithalves" => {
            let (upper, lower) = util::split_8bit_halves(&a);
            json!([hex(&upper), hex(&lower)])
        }
        other => panic!("no such function: {other}"),
    })
}

fn constants() -> Answer {
    use booty_rom::header::{Header, Region, Version};
    use booty_rom::rom_patch::{DEFAULT_TROJAN, SettingsPatcher};
    use booty_rom::settings::model::{NO_FILE, Size};
    use booty_rom::settings::naomi::{DefinitionFile, SettingKind, SettingsManager};
    type P = SettingsPatcher<Vec<u8>>;
    let kinds = [SettingKind::Unknown, SettingKind::System, SettingKind::Game];
    let definitions: Vec<Value> = SettingsManager::built_in()
        .files()?
        .iter()
        .map(|(name, file)| match file {
            DefinitionFile::BuiltIn(text) => json!([name, bytes(text)]),
            DefinitionFile::Path(path) => panic!("not built in: {}", path.display()),
        })
        .collect();
    Ok(json!({
        "definitions": definitions,
        "regions": Region::ALL.map(|r| json!([r.name(), r as u8])),
        "versions": Version::ALL.map(|v| json!([v.name(), v as u8])),
        "header_length": Header::LENGTH,
        "sram_location": P::SRAM_LOCATION,
        "sram_size": P::SRAM_SIZE,
        "eeprom_size": P::EEPROM_SIZE,
        "max_trojan_size": P::MAX_TROJAN_SIZE,
        "chunk_size": booty_rom::binary_diff::CHUNK_SIZE,
        "io_size": booty_rom::file_bytes::BLOCK,
        "no_file": NO_FILE,
        "sizes": [Size::Nibble.name(), Size::Byte.name()],
        "kinds": kinds.map(SettingKind::name),
        "trojan": bytes(DEFAULT_TROJAN),
    }))
}

fn answer(request: &Value) -> Answer {
    let args = Args(request);
    match args.text("op") {
        "util" => util(&args),
        "constants" => constants(),
        "diff" => image::diff(&args),
        "file_bytes" => image::file_bytes(&args),
        "header" => image::header(&args),
        "eeprom" => image::eeprom(&args),
        "generic" => image::generic(&args),
        "patcher" => image::patcher(&args),
        "send" => image::send(&args),
        "config" => settings::config(&args),
        "setting_json" => settings::setting_json(&args),
        "state" => settings::state(&args),
        "manager" => settings::manager(&args),
        "editor" => settings::editor(&args),
        other => panic!("no such request: {other}"),
    }
}

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        serde_json::to_writer(&mut out, &wrap(answer(&request)))?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
