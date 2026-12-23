//! `booty-card make <file> <start> <sectors> <folder> <time>` lays out BOOTY with what is in a folder, for the image.
//! `booty-card grow <card>` stretches BOOTY if it is FAT32, and prints what it found, one `name=value` a line.
//! `booty-card clean <card>` marks BOOTY clean after a full check.
//! `booty-card log <card>` puts the text it is given in BOOTY's log file, on the bytes the file already has.
//! `booty-card name <card> <number> <start>+<sectors>` lets Linux see a section that is not in the table.
//!
//! <card> is an image file, or on a Pi the card itself. Anywhere else a real disk is refused: the running
//! system must have been started from a Booty card, which its kernel command line says.

use booty_card::{
    State,
    exfat::{self, Content, Node},
    grow, kernel, log, mark_clean,
};
use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{Read, stdin},
    os::unix::fs::{FileExt, FileTypeExt},
    path::Path,
    process::ExitCode,
};

/// In the card's partition table, and `CARD_SIGNATURE` in layout.env.
const SIGNATURE: u32 = 0xb007_1e5d;
/// BOOTY's number, as Linux counts.
const SHARED: i32 = 2;
/// How much of the log is compared and written at once.
const BLOCK: usize = 64 << 10;
const USE: &str = "use: booty-card grow|clean|log <card>, name <card> <number> <start>+<sectors>, \
                   or make <file> <start> <sectors> <folder> <time>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("booty-card: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str]) -> Result<(), Box<dyn Error>> {
    match args {
        ["grow", path] => {
            let (mut card, real) = open(path)?;
            let report = grow(&mut card, SIGNATURE)?;
            if real {
                kernel::resize(&card, SHARED, report.start, report.sectors)?;
            }
            println!("sectors={}\ngrown={}\nexfat={}", report.sectors, report.grown, report.exfat);
            println!(
                "state={}",
                match report.state {
                    State::Clean => "clean",
                    State::Dirty => "dirty",
                    State::Other => "other",
                }
            );
        }
        ["clean", path] => mark_clean(&mut open(path)?.0, SIGNATURE)?,
        ["log", path] => write_log(&mut open(path)?.0)?,
        ["make", file, start, sectors, folder, time] => {
            let time = time.parse()?;
            let mut nodes = nodes(Path::new(folder), time)?;
            nodes.push(log::folder(time));
            let made = exfat::make(start.parse()?, sectors.parse()?, &nodes).ok_or("it does not fit")?;
            fs::write(file, made)?;
        }
        ["name", path, number, place] => {
            let (start, sectors) = place.split_once('+').ok_or(USE)?;
            kernel::add(&open(path)?.0, number.parse()?, start.parse()?, sectors.parse()?)?;
        }
        _ => return Err(USE.into()),
    }
    Ok(())
}

/// The card, and whether it is a real one.
fn open(path: &str) -> Result<(File, bool), Box<dyn Error>> {
    let kind = fs::metadata(path)?.file_type();
    let started_from_card = || -> std::io::Result<bool> {
        Ok(fs::read_to_string("/proc/cmdline")?.split_whitespace().any(|word| word == "boot=booty"))
    };
    if !kind.is_file() && !(kind.is_block_device() && started_from_card()?) {
        return Err(format!("{path} is a real disk and this is not Booty's Pi; nothing was touched").into());
    }
    Ok((OpenOptions::new().read(true).write(true).open(path)?, !kind.is_file()))
}

/// Everything in a folder, by name.
fn nodes(folder: &Path, time: u32) -> Result<Vec<Node>, Box<dyn Error>> {
    let mut paths = fs::read_dir(folder)?.map(|entry| Ok(entry?.path())).collect::<Result<Vec<_>, std::io::Error>>()?;
    paths.sort();
    let node = |path: &Path| {
        let content = if path.is_dir() { Content::Folder(nodes(path, time)?) } else { Content::File(fs::read(path)?) };
        let name = path.file_name().and_then(|name| name.to_str()).ok_or("a name is not UTF-8")?;
        Ok(Node::new(name, content, time).ok_or("a name is too long")?)
    };
    paths.iter().map(|path| node(path)).collect()
}

/// Only bytes of the log's own content are ever written, and only those that differ. So a power cut can spoil a line of
/// the log and nothing else, and a file system that is open for reading never notices.
fn write_log(card: &mut File) -> Result<(), Box<dyn Error>> {
    let Some(places) = log::places(card, SIGNATURE)? else {
        println!("no log file to write to");
        return Ok(());
    };
    let mut text = Vec::new();
    stdin().take(log::SIZE).read_to_end(&mut text)?;
    let page = log::page(&text, places.iter().map(|place| place.end - place.start).sum());
    let mut page = &page[..];
    for place in places {
        let (own, rest) = page.split_at((place.end - place.start) as usize);
        page = rest;
        for (n, new) in own.chunks(BLOCK).enumerate() {
            let at = place.start + (n * BLOCK) as u64;
            let mut old = vec![0; new.len()];
            card.read_exact_at(&mut old, at)?;
            if old != new {
                card.write_all_at(new, at)?;
            }
        }
    }
    card.sync_all()?;
    Ok(())
}
