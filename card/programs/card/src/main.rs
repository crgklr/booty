//! `booty-card grow <card>` stretches BOOTY and prints what it found, one `name=value` a line.
//! `booty-card clean <card>` marks BOOTY clean after a full check.
//! `booty-card name <card> <number> <start>+<sectors>` lets Linux see a section that is not in the table.
//!
//! <card> is an image file, or on a Pi the card itself. Anywhere else a real disk is refused: the running
//! system must have been started from a Booty card, which its kernel command line says.

use booty_card::{State, grow, kernel, mark_clean};
use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    os::unix::fs::FileTypeExt,
    process::ExitCode,
};

/// In the card's partition table, and `CARD_SIGNATURE` in layout.env.
const SIGNATURE: u32 = 0xb007_1e5d;
/// BOOTY's number, as Linux counts.
const SHARED: i32 = 2;
const USE: &str = "use: booty-card grow|clean <card>, or name <card> <number> <start>+<sectors>";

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
            println!("sectors={}\ngrown={}", report.sectors, report.grown);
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
