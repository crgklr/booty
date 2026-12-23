//! Windows: anyone may look at drives, close and eject them, but only an administrator may write to one. So a small
//! program of our own is started with those rights, after Windows has asked, and is sent the image.

mod calls;
mod disk;
mod writer;

pub use writer::helper;

use crate::{
    Drive, DriveId, Problem, file,
    grow::Inside,
    job::Reporter,
    real::{Computer, Found},
};
use calls::{Helper, Pipe, control};
use std::{
    env,
    fs::File,
    hash::{BuildHasher, RandomState},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    thread,
};
use windows_sys::Win32::{Foundation::ERROR_CANCELLED, System::Ioctl::IOCTL_STORAGE_EJECT_MEDIA};
use writer::{Answer, Order, PIPES};

/// Beside the app's own program.
const HELPER: &str = "booty-sd-writer.exe";

pub(crate) struct Windows;

pub(crate) fn this_computer() -> Windows {
    Windows
}

fn stopped(e: io::Error) -> Problem {
    Problem::PartMissing(format!("{HELPER} ({e})"))
}

fn start_helper(name: &str) -> Result<Helper, Problem> {
    let app = env::current_exe().map_err(stopped)?;
    let program = app.with_file_name(HELPER);
    if !program.is_file() {
        return Err(Problem::PartMissing(HELPER.into()));
    }
    Helper::start(&program, name).map_err(|e| match e.raw_os_error() {
        Some(code) if code == ERROR_CANCELLED as i32 => Problem::NotAllowed,
        _ => stopped(e),
    })
}

impl Computer for Windows {
    fn found(&self) -> Result<Vec<Found>, Problem> {
        Ok(disk::all())
    }

    fn write(&self, id: &DriveId, image: &Path, inside: &Inside, report: &mut Reporter) -> Result<(), Problem> {
        // Not to be guessed, and used once.
        let name = format!("{:016x}{:016x}", RandomState::new().hash_one(0), RandomState::new().hash_one(1));
        let to = Pipe::new(&format!("{PIPES}{name}-to")).map_err(stopped)?;
        let from = Pipe::new(&format!("{PIPES}{name}-from")).map_err(stopped)?;
        let helper = start_helper(&name)?;
        let to = to.connect(&helper).map_err(stopped)?;
        let from = from.connect(&helper).map_err(stopped)?;

        let order =
            Order { drive: id.clone(), size: inside.size, sha256: inside.sha256, changes: inside.changes.clone() };
        let image = file::uncompressed(image)?;
        let sending = thread::spawn(move || send(to, &order, image));
        let end = listen(BufReader::new(from), report);
        // The helper ends when both pipes are closed, and lets go of the drive then.
        let _ = sending.join();
        helper.ended(30_000);
        end.unwrap_or_else(|| {
            let there = disk::all().iter().any(|f| f.drive.id.path == id.path);
            Err(if there { Problem::WriteFailed(format!("{HELPER} stopped")) } else { Problem::CardGone })
        })
    }

    fn mount(&self, drive: &Drive, volume: usize) -> Result<PathBuf, Problem> {
        // Windows gives letters by itself. Where it has been told not to, the volume's own name works as well.
        let number = disk::number(&drive.id).ok_or(Problem::CardGone)?;
        let mut volumes = disk::all_volumes().into_iter().filter(|lies| lies.on.contains(&number));
        volumes.nth(volume).map(|lies| lies.volume).ok_or(Problem::CardGone)
    }

    fn eject(&self, drive: &Drive) -> Result<(), Problem> {
        let volumes = writer::close_volumes(disk::number(&drive.id).ok_or(Problem::CardGone)?)?;
        // Everything is written now. Not every reader can let go of what is in it.
        if let Some(volume) = volumes.first() {
            let _ = control(volume, IOCTL_STORAGE_EJECT_MEDIA, &[], &mut []);
        }
        Ok(())
    }
}

/// An error here means that the helper has stopped listening, and it says why itself.
fn send(mut to: File, order: &Order, image: impl Read) -> io::Result<()> {
    to.write_all((serde_json::to_string(order)? + "\n").as_bytes())?;
    io::copy(&mut BufReader::with_capacity(1 << 20, image), &mut to).map(drop)
}

/// `None` if the helper ended without a last word.
fn listen(from: BufReader<File>, report: &mut Reporter) -> Option<Result<(), Problem>> {
    for line in from.lines() {
        match serde_json::from_str(&line.ok()?).ok()? {
            Answer::At(stage, done, total) => {
                if let Err(canceled) = report.at(stage, done, total) {
                    return Some(Err(canceled));
                }
            }
            Answer::End(end) => return Some(end),
        }
    }
    None
}
