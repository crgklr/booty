//! What Booty would send for a request, read back in uneven pieces and in the windows the question names.

use crate::{blob, hash::Sha256, region};
use booty_rom::{Choice, EepromPlan, Half, Patch, Request, prepare};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, Read, Seek, SeekFrom},
};

fn read(from: &mut impl Read, mut left: u64, size: usize) -> io::Result<(u64, String)> {
    let (mut sum, mut buffer, mut total) = (Sha256::new(), vec![0; size], 0);
    while left > 0 {
        let count = from.read(&mut buffer[..size.min(left as usize)])?;
        if count == 0 {
            break;
        }
        sum.add(&buffer[..count]);
        total += count as u64;
        left -= count as u64;
    }
    Ok((total, sum.finish()))
}

fn answer(q: &Value) -> Result<Value, String> {
    let folder = std::env::var("BOOTY_TEST_ROMS").expect("BOOTY_TEST_ROMS");
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let request = Request {
        patches: q["patches"].as_array().unwrap().iter().map(|p| Patch::new(text(&p[0]), &text(&p[1]))).collect(),
        force_free_play: q["free play"] == true,
        force_silent_attract: q["silence"] == true,
        eeprom: match &q["eeprom"] {
            Value::Null => None,
            v if v["b"].is_null() => Some(EepromPlan::Choices {
                region: region(&v["region"]),
                choices: v["choices"].as_array().unwrap().iter().map(|c| {
                    Choice::new(if c[0] == "system" { Half::System } else { Half::Game }, text(&c[1]), text(&c[2]))
                }).collect(),
            }),
            v => Some(EepromPlan::Saved(blob(v))),
        },
        sram: if q["sram"].is_null() { None } else { Some(blob(&q["sram"])) },
    };
    let file = fs::File::open(format!("{folder}/{}", text(&q["game"]))).map_err(|e| e.to_string())?;
    let mut image = prepare(file, &request).map_err(|e| e.to_string())?;
    let bad = |e: io::Error| format!("reading: {e}");
    let crc = image.crc().map_err(bad)?;
    let (length, sum) = read(&mut image, u64::MAX, 32749).map_err(bad)?;
    let mut windows = Vec::new();
    for w in q["windows"].as_array().unwrap() {
        image.seek(SeekFrom::Start(w[0].as_u64().unwrap())).map_err(bad)?;
        windows.push(read(&mut image, w[1].as_u64().unwrap(), w[2].as_u64().unwrap() as usize).map_err(bad)?.1);
    }
    Ok(json!({"length": [image.len(), length], "crc": crc, "sha256": sum, "windows": windows,
              "patches": image.patches().iter().map(|(n, o)| json!([n, format!("{o:?}")])).collect::<Value>()}))
}

pub fn run(requests: &str) {
    for line in io::BufReader::new(fs::File::open(requests).unwrap()).lines() {
        let q: Value = serde_json::from_str(&line.unwrap()).unwrap();
        println!("{}", match answer(&q) {
            Ok(v) => json!({"id": q["id"], "ok": v}),
            Err(e) => json!({"id": q["id"], "err": e}),
        });
    }
}
