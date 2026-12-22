//! Game images: patch files, headers, EEPROMs, and attaching settings.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use booty_rom::binary_diff::{self, Patchable};
use booty_rom::data::RomData;
use booty_rom::eeprom::{self, Eeprom, Part};
use booty_rom::file_bytes::FileBytes;
use booty_rom::generic_patch;
use booty_rom::header::{Date, EepromDefaults, Executable, Header, Region, Section, Version};
use booty_rom::rom_patch::{
    Note, SettingsPatcher, add_or_update_section, add_or_update_trojan, change, get_config, patch_bytesequence,
};
use booty_rom::{Choice, EepromPlan, Half, Patch, PrepareError, Request, prepare};
use booty_rom::{Error, Result};
use serde_json::{Value, json};

use crate::convert::{Args, bytes, hex, texts, unhex};
use crate::settings::region;
use crate::{Answer, wrap};

/// A file that is gone once closed.
pub fn temp_file(data: &[u8]) -> File {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let name = format!("booty-parity-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let path = std::env::temp_dir().join(name);
    let mut file = File::options().read(true).write(true).create_new(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file.write_all(data).unwrap();
    file
}

fn whole(file: &mut File) -> Vec<u8> {
    let mut out = Vec::new();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.read_to_end(&mut out).unwrap();
    out
}

/// What a `FileBytes` holds, read three ways: as the source reads it, as it
/// would be written out, and as Booty sends it.
fn contents(image: &FileBytes<File>) -> Answer {
    let mut out = temp_file(&[]);
    image.write_to(&mut out)?;
    let written = whole(&mut out);
    let mut sent = vec![0; image.len()? as usize];
    let mut at = 0;
    while at < sent.len() {
        let end = sent.len().min(at + 1000);
        at += image.read_at(at as u64, &mut sent[at..end])?;
    }
    Ok(json!([bytes(&image.slice(None, None, None)?), bytes(&written), bytes(&sent)]))
}

/// A file of zeros with a few places filled in, however long it is.
fn sparse_file(spec: &Value) -> File {
    let mut file = temp_file(&[]);
    file.set_len(spec["sparse"].as_u64().unwrap()).unwrap();
    for part in spec["set"].as_array().unwrap() {
        file.seek(SeekFrom::Start(part[0].as_u64().unwrap())).unwrap();
        file.write_all(&unhex(part[1].as_str().unwrap())).unwrap();
    }
    file
}

/// The image a request works on, with any changes already laid over it.
fn open(spec: &Value) -> Result<FileBytes<File>> {
    let file = match spec["rom"].as_str() {
        Some(path) => File::open(path)?,
        None if !spec["sparse"].is_null() => sparse_file(spec),
        None => temp_file(&unhex(spec["hex"].as_str().unwrap())),
    };
    let mut image = FileBytes::new(file)?;
    for step in spec["before"].as_array().into_iter().flatten() {
        step_file(std::slice::from_mut(&mut image), step)?;
    }
    Ok(image)
}

/// What came out of a call on an image. A whole game is judged by the parts
/// that can change, unless the judge asks for all of it.
fn dump_file(image: &FileBytes<File>, spec: &Value) -> Answer {
    if spec["look"].is_null() {
        return contents(image);
    }
    let mut out = vec![json!(image.len()?)];
    for part in spec["look"].as_array().unwrap() {
        let (from, to) = (part[0].as_i64().unwrap(), part[1].as_i64().unwrap());
        out.push(bytes(&image.slice(Some(from), Some(to), None)?));
    }
    if spec["whole"] == true {
        let mut crc = crc32fast::Hasher::new();
        let mut buffer = vec![0; 1 << 20];
        let mut at = 0;
        loop {
            let count = image.read_at(at, &mut buffer)?;
            if count == 0 {
                break;
            }
            crc.update(&buffer[..count]);
            at += count as u64;
        }
        out.push(json!(!crc.finalize()));
    }
    Ok(out.into())
}

pub fn diff(args: &Args) -> Answer {
    let lines = args.texts("lines");
    let (reverse, ignore) = (args.flag("reverse"), args.flag("ignore"));
    fn run<D: Patchable>(
        args: &Args,
        lines: &[String],
        reverse: bool,
        ignore: bool,
        data: Result<D>,
        other: impl FnOnce() -> Result<D>,
        dump: impl Fn(&D) -> Answer,
    ) -> Answer {
        let data = data?;
        Ok(match args.text("fn") {
            "diff" => json!(binary_diff::diff(&data, &other()?)?),
            "patch" => dump(&binary_diff::patch(&data, lines, reverse, ignore)?)?,
            "can_patch" => {
                let problem = binary_diff::cannot_patch(&data, lines, reverse, ignore)?;
                json!([problem.is_none(), problem.unwrap_or_default()])
            }
            other => panic!("no such call: {other}"),
        })
    }
    match args.text("fn") {
        "size" => Ok(json!(binary_diff::size(&lines)?.map(|size| size.to_string()))),
        "description" => Ok(json!(binary_diff::description(&lines))),
        "needed_amount" => Ok(json!(binary_diff::needed_amount(&lines)?.to_string())),
        _ if args.flag("file") => run(
            args,
            &lines,
            reverse,
            ignore,
            open(args.get("image")),
            || open(args.get("other")),
            |image| dump_file(image, args.get("image")),
        ),
        _ => {
            let plain = |key: &str| unhex(args.get(key)["hex"].as_str().unwrap());
            run(args, &lines, reverse, ignore, Ok(plain("image")), || Ok(plain("other")), |image| Ok(bytes(image)))
        }
    }
}

fn at(step: &Value, i: usize) -> Option<i64> {
    step[i].as_i64()
}

fn data(step: &Value, i: usize) -> Vec<u8> {
    unhex(step[i].as_str().unwrap())
}

/// One call on one of several images. The new image, if there is one.
fn step_file(images: &mut [FileBytes<File>], step: &Value) -> Result<(Value, Option<FileBytes<File>>)> {
    let i = at(step, 1).unwrap() as usize % images.len();
    let mut made = None;
    let out = match step[0].as_str().unwrap() {
        "clone" => {
            made = Some(images[i].clone());
            Value::Null
        }
        "append" => {
            images[i].append(&data(step, 2))?;
            Value::Null
        }
        "append_image" => {
            let other = &images[at(step, 2).unwrap() as usize % images.len()];
            let bytes = other.slice(None, None, None)?;
            images[i].append(&bytes)?;
            Value::Null
        }
        "plus" => {
            made = Some(images[i].plus(&data(step, 2))?);
            Value::Null
        }
        "plus_image" => {
            let other = &images[at(step, 2).unwrap() as usize % images.len()];
            let bytes = other.slice(None, None, None)?;
            made = Some(images[i].plus(&bytes)?);
            Value::Null
        }
        "truncate" => {
            images[i].truncate(at(step, 2).unwrap())?;
            Value::Null
        }
        "len" => json!(images[i].len()?),
        "at" => json!(images[i].at(at(step, 2).unwrap())?),
        "slice" => bytes(&images[i].slice(at(step, 2), at(step, 3), at(step, 4))?),
        "set_at" => {
            images[i].set_at(at(step, 2).unwrap(), at(step, 3).unwrap() as u8)?;
            Value::Null
        }
        "set_slice" => {
            images[i].set_slice(at(step, 2), at(step, 3), at(step, 4), &data(step, 5))?;
            Value::Null
        }
        "search" => json!(images[i].search(&data(step, 2), at(step, 3), at(step, 4))?),
        "search_image" => {
            let needle = images[step[2].as_u64().unwrap() as usize % images.len()].slice(None, None, None)?;
            json!(images[i].search(&needle, None, None)?)
        }
        "write_to" => {
            let mut out = temp_file(&data(step, 2));
            images[i].write_to(&mut out)?;
            bytes(&whole(&mut out))
        }
        "write_back" => {
            images[i].write_back()?;
            Value::Null
        }
        "handle" => images[i].with_handle(|file| bytes(&whole(file))),
        other => panic!("no such call: {other}"),
    };
    Ok((out, made))
}

pub fn file_bytes(args: &Args) -> Answer {
    let mut images = vec![open(args.get("image"))?];
    let mut out = Vec::new();
    for step in args.list("steps") {
        out.push(match step_file(&mut images, step) {
            Ok((value, made)) => {
                images.extend(made);
                json!({ "ok": value })
            }
            Err(error) => wrap(Err(error)),
        });
    }
    Ok(out.into())
}

fn dump_executable(executable: &Executable) -> Value {
    let sections: Vec<Value> =
        executable.sections.iter().map(|s| json!([s.offset, s.length, s.load_address, s.to_string()])).collect();
    json!([executable.entrypoint, sections, executable.to_string()])
}

fn load_executable(value: &Value) -> Executable {
    let number = |value: &Value| value.as_u64().unwrap() as u32;
    Executable {
        entrypoint: number(&value[0]),
        sections: value[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| Section { offset: number(&s[0]), length: number(&s[1]), load_address: number(&s[2]) })
            .collect(),
    }
}

fn dump_defaults(d: &EepromDefaults) -> Value {
    json!([
        d.region as u8,
        d.apply_settings,
        d.force_vertical,
        d.force_silent,
        d.chute,
        d.coin_setting,
        d.coin_1_rate,
        d.coin_2_rate,
        d.credit_rate,
        d.bonus,
        d.sequences,
        d.to_string()
    ])
}

fn load_defaults(v: &Value) -> EepromDefaults {
    let byte = |i: usize| v[i].as_u64().unwrap() as u8;
    let truth = |i: usize| v[i].as_bool().unwrap();
    EepromDefaults {
        region: region(&v[0]),
        apply_settings: truth(1),
        force_vertical: truth(2),
        force_silent: truth(3),
        chute: v[4].as_str().unwrap().to_owned(),
        coin_setting: byte(5),
        coin_1_rate: byte(6),
        coin_2_rate: byte(7),
        credit_rate: byte(8),
        bonus: byte(9),
        sequences: texts(&v[10]),
    }
}

fn step_header(header: &mut Header, step: &Value) -> Answer {
    let value = &step[1];
    let text = || value.as_str().unwrap();
    let ints = || -> Vec<i64> { value.as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect() };
    let changed = match step[0].as_str().unwrap() {
        "valid" => return Ok(header.valid().into()),
        "version" => return Ok((header.version()? as u8).into()),
        "publisher" => return Ok(header.publisher()?.into()),
        "names" => return Ok(header.names()?.into_values().collect()),
        "sequencetexts" => return Ok(header.sequence_texts()?.into()),
        "defaults" => return Ok(header.defaults()?.values().map(dump_defaults).collect()),
        "date" => {
            let date = header.date()?;
            return Ok(json!([date.year(), date.month(), date.day(), date.to_string()]));
        }
        "serial" => return Ok(hex(&header.serial()?)),
        "regions" => return Ok(header.regions()?.into_iter().map(|r| r as u8).collect()),
        "players" => return Ok(json!(header.players()?)),
        "frequencies" => return Ok(json!(header.frequencies()?)),
        "orientations" => return Ok(json!(header.orientations()?)),
        "servicetype" => return Ok(header.service_type()?.into()),
        "main_executable" => return Ok(dump_executable(&header.main_executable()?)),
        "test_executable" => return Ok(dump_executable(&header.test_executable()?)),
        "set_version" => header.set_version(Version::ALL[value.as_u64().unwrap() as usize - 1]),
        "set_publisher" => header.set_publisher(text()),
        "set_names" => {
            let names = value
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| (region(&entry[0]), entry[1].as_str().unwrap().to_owned()))
                .collect();
            header.set_names(&names)
        }
        "set_sequencetexts" => header.set_sequence_texts(&texts(value)),
        "set_defaults" => {
            // A region given twice keeps its first place and its last value, as
            // in the dictionary the source takes.
            let mut defaults: Vec<(Region, EepromDefaults)> = Vec::new();
            for entry in value.as_array().unwrap() {
                let (key, new) = (region(&entry[0]), load_defaults(&entry[1]));
                match defaults.iter_mut().find(|(known, _)| *known == key) {
                    Some((_, old)) => *old = new,
                    None => defaults.push((key, new)),
                }
            }
            header.set_defaults(&defaults)
        }
        "set_date" => {
            let part = |i: usize| value[i].as_u64().unwrap();
            header.set_date(Date::new(part(0) as u16, part(1) as u8, part(2) as u8)?)
        }
        "set_serial" => header.set_serial(&unhex(text())),
        "set_regions" => {
            let regions: Vec<Region> = value.as_array().unwrap().iter().map(region).collect();
            header.set_regions(&regions)
        }
        "set_players" => header.set_players(&ints()),
        "set_frequencies" => header.set_frequencies(&ints()),
        "set_orientations" => {
            let all = texts(value);
            header.set_orientations(&all.iter().map(String::as_str).collect::<Vec<_>>())
        }
        "set_servicetype" => header.set_service_type(text()),
        "set_main_executable" => header.set_main_executable(&load_executable(value)),
        "set_test_executable" => header.set_test_executable(&load_executable(value)),
        other => panic!("no such call: {other}"),
    };
    // Even a refused change may have changed something.
    Ok(json!([wrap(changed.map(|()| Value::Null)), hex(header.data())]))
}

pub fn header(args: &Args) -> Answer {
    let mut header = if args.flag("default") {
        Header::default()
    } else if args.flag("file") {
        Header::of(&open(args.get("image"))?)?
    } else {
        Header::of(&unhex(args.get("image")["hex"].as_str().unwrap()))?
    };
    let mut out = vec![hex(header.data())];
    out.extend(args.list("steps").iter().map(|step| wrap(step_header(&mut header, step))));
    Ok(out.into())
}

fn step_eeprom(eeprom: &mut Eeprom, parts: &mut Vec<Part>, step: &Value) -> Answer {
    let part = |parts: &[Part]| parts[at(step, 1).unwrap() as usize % parts.len()];
    match step[0].as_str().unwrap() {
        "data" => return Ok(hex(&eeprom.data())),
        "serial" => return Ok(hex(&eeprom.serial())),
        "length" => return Ok(eeprom.length().into()),
        "set_length" => eeprom.set_length(at(step, 1).unwrap())?,
        "system" => parts.push(eeprom.system()),
        "game" => parts.push(eeprom.game()),
        "set_system" => eeprom.set_system(&data(step, 1))?,
        "set_game" => eeprom.set_game(&data(step, 1))?,
        "get" => return Ok(eeprom.get(at(step, 1).unwrap())?.into()),
        "slice" => return Ok(hex(&eeprom.slice(at(step, 1), at(step, 2), at(step, 3))?)),
        "set" => eeprom.set(at(step, 1).unwrap(), at(step, 2).unwrap() as u8)?,
        "set_slice" => {
            eeprom.set_slice(at(step, 1), at(step, 2), at(step, 3), &data(step, 4))?;
        }
        "part" => {
            let part = part(parts);
            return Ok(json!([part.name(), part.valid(eeprom), hex(&part.data(eeprom))]));
        }
        "part_set_data" => part(parts).set_data(eeprom, &data(step, 2))?,
        "part_get" => return Ok(part(parts).get(eeprom, at(step, 2).unwrap())?.into()),
        "part_slice" => {
            let bytes = part(parts).slice(eeprom, at(step, 2), at(step, 3), at(step, 4))?;
            return Ok(hex(&bytes));
        }
        "part_set" => {
            part(parts).set(eeprom, at(step, 2).unwrap(), at(step, 3).unwrap() as u8)?;
        }
        "part_set_slice" => {
            let part = part(parts);
            part.set_slice(eeprom, at(step, 2), at(step, 3), at(step, 4), &data(step, 5))?;
        }
        other => panic!("no such call: {other}"),
    }
    Ok(Value::Null)
}

pub fn eeprom(args: &Args) -> Answer {
    match args.text("fn") {
        "crc" => return Ok(hex(&eeprom::crc(&args.bytes("data")))),
        "validate" => {
            let serial = args.get("serial").as_str().map(|s| unhex(s).try_into().unwrap());
            return Ok(eeprom::validate(&args.bytes("data"), serial).into());
        }
        _ => {}
    }
    let file = args.flag("file").then(|| FileBytes::new(temp_file(&args.bytes("data")))).transpose()?;
    let mut eeprom = match (args.text("fn"), &file) {
        ("default", _) => {
            let system = args.get("system");
            let system = (!system.is_null()).then(|| load_defaults(system));
            let game = args.get("game").as_str().map(unhex);
            Eeprom::default_for(&args.bytes("serial"), system.as_ref(), game.as_deref())?
        }
        (_, Some(file)) => Eeprom::load(file)?,
        _ => Eeprom::new(&args.bytes("data"))?,
    };
    let mut parts = vec![eeprom.system(), eeprom.game()];
    let mut out = Vec::new();
    for step in args.list("steps") {
        let answer = step_eeprom(&mut eeprom, &mut parts, step);
        // The source's own copy is broken after this, so nothing follows.
        let broken = matches!(&answer, Err(Error::Logic(message)) if message == "Logic error!");
        out.push(wrap(answer));
        if broken {
            return Ok(out.into());
        }
    }
    out.push(match &file {
        Some(file) => contents(&eeprom.store(file)?)?,
        None => hex(&eeprom.data()),
    });
    Ok(out.into())
}

pub fn generic(args: &Args) -> Answer {
    fn run<D: RomData>(args: &Args, image: &D, dump: impl Fn(&D) -> Answer) -> Answer {
        dump(&match args.text("fn") {
            "force_freeplay" => generic_patch::force_freeplay(image)?,
            _ => generic_patch::force_no_attract_sound(image)?,
        })
    }
    let spec = args.get("image");
    if args.flag("file") {
        run(args, &open(spec)?, |image| dump_file(image, spec))
    } else {
        run(args, &load_plain(spec), |image| dump_plain(image, spec))
    }
}

/// The image as plain bytes in memory.
fn load_plain(spec: &Value) -> Vec<u8> {
    match spec["rom"].as_str() {
        None => unhex(spec["hex"].as_str().unwrap()),
        Some(path) => {
            let limit = spec["limit"].as_u64().unwrap_or(u64::MAX);
            let mut out = Vec::new();
            File::open(path).unwrap().take(limit).read_to_end(&mut out).unwrap();
            out
        }
    }
}

#[allow(clippy::ptr_arg)]
fn dump_plain(image: &Vec<u8>, _: &Value) -> Answer {
    Ok(bytes(image))
}

fn step_patcher<D: RomData>(patcher: &mut SettingsPatcher<D>, step: &Value, dump: &dyn Fn(&D) -> Answer) -> Answer {
    let mut said: Vec<String> = Vec::new();
    let mut say = |note: Note| said.push(note.to_string());
    let changed = match step[0].as_str().unwrap() {
        "data" => return dump(patcher.data()),
        "serial" => return Ok(hex(&patcher.serial()?)),
        "rom" => return Ok(hex(patcher.rom()?.data())),
        "rom_set_serial" => {
            patcher.rom()?.set_serial(&data(step, 1))?;
            return Ok(Value::Null);
        }
        "has_eeprom" => return Ok(patcher.has_eeprom()?.into()),
        "eeprom_info" => {
            let info = patcher.eeprom_info()?;
            return Ok(json!(info.map(|info| {
                let (year, month, day) = info.date;
                json!([info.enable_debugging, year, month, day])
            })));
        }
        "get_eeprom" => return Ok(json!(patcher.get_eeprom()?.map(|bytes| hex(&bytes)))),
        "put_eeprom" => patcher.put_eeprom(&data(step, 1), step[2] == true, &mut say),
        "has_sram" => return Ok(patcher.has_sram()?.into()),
        "get_sram" => return Ok(json!(patcher.get_sram()?.map(|sram| bytes(&sram)))),
        "put_sram" => patcher.put_sram(&filled(&step[1]), &mut say),
        other => panic!("no such call: {other}"),
    };
    let changed = wrap(changed.map(|()| Value::Null));
    let silent = step[3] == true;
    Ok(json!([changed, if silent { Vec::new() } else { said }]))
}

/// Bytes given in full, or as a length and what to repeat.
fn filled(value: &Value) -> Vec<u8> {
    match value.as_str() {
        Some(text) => unhex(text),
        None => {
            let pattern = data(value, 1);
            let length = at(value, 0).unwrap() as usize;
            pattern.iter().copied().cycle().take(length).collect()
        }
    }
}

fn run_patcher<D: RomData>(args: &Args, image: D, dump: &dyn Fn(&D) -> Answer) -> Answer {
    let mut said: Vec<String> = Vec::new();
    let mut say = |note: Note| said.push(note.to_string());
    let trojan = match args.get("trojan") {
        Value::Null => None,
        Value::String(text) if text == "default" => Some(booty_rom::rom_patch::DEFAULT_TROJAN.to_vec()),
        other => Some(filled(other)),
    };
    let mut header = args.get("header").as_str().map(|text| Header::new(&unhex(text)));
    let given = |header: &Option<Header>| json!(header.as_ref().map(|header| hex(header.data())));
    let made = match args.text("fn") {
        "steps" => {
            let mut patcher = SettingsPatcher::new(&image, trojan.as_deref())?;
            let steps = args.list("steps");
            return Ok(steps.iter().map(|step| wrap(step_patcher(&mut patcher, step, dump))).collect());
        }
        "get_config" => {
            let config = get_config(&image, args.int("start"), args.int("end"))?;
            let (year, month, day) = config.date;
            return Ok(json!([config.original_start, config.trojan_start, config.debug, [year, month, day]]));
        }
        "change" => {
            let mut image = image.clone();
            change(&mut image, &args.bytes("bytes"), args.int("at").unwrap())?;
            return dump(&image);
        }
        "patch_bytesequence" => {
            let mut image = image.clone();
            let sentinel = args.int("sentinel").unwrap() as u8;
            patch_bytesequence(&mut image, sentinel, &args.bytes("bytes"))?;
            return dump(&image);
        }
        "add_or_update_section" => add_or_update_section(
            &image,
            args.int("location").unwrap() as u32,
            &filled(args.get("section")),
            header.as_mut(),
            &mut say,
        ),
        "add_or_update_trojan" => add_or_update_trojan(
            &image,
            &trojan.unwrap(),
            args.int("debug").unwrap() as u32,
            args.int("options").unwrap() as u32,
            &args.bytes("chunk"),
            header.as_mut(),
            &mut say,
        ),
        other => panic!("no such call: {other}"),
    };
    Ok(json!([wrap(made.and_then(|image| dump(&image))), given(&header), said]))
}

pub fn patcher(args: &Args) -> Answer {
    let spec = args.get("image");
    if args.flag("file") {
        run_patcher(args, open(spec)?, &|image| dump_file(image, spec))
    } else {
        run_patcher(args, load_plain(spec), &|image| dump_plain(image, spec))
    }
}

/// Booty's own way in, against the source's way of preparing a game to send.
pub fn send(args: &Args) -> Answer {
    let spec = args.get("image");
    let file = match spec["rom"].as_str() {
        Some(path) => File::open(path)?,
        None => sparse_file(spec),
    };
    let lines =
        |patch: &Value| patch.as_array().unwrap().iter().map(|line| line.as_str().unwrap().to_owned()).collect();
    let choices = |list: &Value| -> Vec<Choice> {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let part = |value: &Value| if value == "system" { Half::System } else { Half::Game };
        list.as_array().unwrap().iter().map(|c| Choice::new(part(&c[0]), text(&c[1]), text(&c[2]))).collect()
    };
    let request = Request {
        patches: args
            .get("patches")
            .as_array()
            .unwrap()
            .iter()
            .map(|patch| Patch { name: "patch".into(), lines: lines(patch) })
            .collect(),
        eeprom: match args.get("choices") {
            Value::Null => None,
            list => Some(EepromPlan::Choices { region: region(args.get("region")), choices: choices(list) }),
        },
        sram: Some(args.get("sram")).filter(|sram| !sram.is_null()).map(filled),
        ..Request::default()
    };
    let mut image = prepare(file, &request).map_err(|error| match error {
        PrepareError::File(reason)
        | PrepareError::Patch { reason, .. }
        | PrepareError::Settings(reason)
        | PrepareError::Sram(reason) => reason,
        other => panic!("no such request: {other}"),
    })?;
    let mut out = vec![json!(image.len())];
    for part in spec["look"].as_array().unwrap() {
        let (from, to) = (part[0].as_u64().unwrap(), part[1].as_u64().unwrap());
        image.seek(SeekFrom::Start(from))?;
        let mut held = Vec::new();
        (&mut image).take(to - from).read_to_end(&mut held)?;
        out.push(bytes(&held));
    }
    if spec["whole"] == true {
        out.push(json!(image.crc()?));
    }
    Ok(out.into())
}
