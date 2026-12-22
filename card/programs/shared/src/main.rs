//! `booty-shared grow <card>` stretches BOOTY and prints what it found, one `name=value` a line.
//! `booty-shared clean <card>` marks BOOTY clean after a full check.
//!
//! <card> is an image file, or on a Pi the card itself. Anywhere else a real disk is refused: the running
//! system must have been started from a Booty card, which its kernel command line says.

use booty_shared::{State, grow, mark_clean};
use std::{
    error::Error,
    fs::{self, OpenOptions},
    os::unix::fs::FileTypeExt,
    process::ExitCode,
};

/// In the card's partition table, and `CARD_SIGNATURE` in layout.env.
const SIGNATURE: u32 = 0xb007_1e5d;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("booty-shared: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [job, path] = args.as_slice() else {
        return Err("use: booty-shared grow|clean <card>".into());
    };
    if !fs::metadata(path)?.file_type().is_file() && !on_a_booty_card(path)? {
        return Err(format!("{path} is a real disk and this is not Booty's Pi; nothing was touched").into());
    }
    let mut card = OpenOptions::new().read(true).write(true).open(path)?;
    match job.as_str() {
        "grow" => {
            let report = grow(&mut card, SIGNATURE)?;
            println!("start={}\nsectors={}\ngrown={}", report.start, report.sectors, report.grown);
            println!(
                "state={}",
                match report.state {
                    State::Clean => "clean",
                    State::Dirty => "dirty",
                    State::Other => "other",
                }
            );
        }
        "clean" => mark_clean(&mut card, SIGNATURE)?,
        _ => return Err("use: booty-shared grow|clean <card>".into()),
    }
    Ok(())
}

fn on_a_booty_card(path: &str) -> std::io::Result<bool> {
    let started_from_card = fs::read_to_string("/proc/cmdline")?.split_whitespace().any(|word| word == "boot=booty");
    Ok(started_from_card && fs::metadata(path)?.file_type().is_block_device())
}
