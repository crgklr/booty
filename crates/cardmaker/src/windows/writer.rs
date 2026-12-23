//! The helper with administrator rights. It is told which drive and what is coming, looks for itself whether that is a
//! drive that may be written, writes, reads back, and ends. It reads no files and knows no names but the drive's.

use super::{
    calls::control,
    disk::{about, all_volumes, device, drive_path, number},
};
use crate::{
    DriveId, Problem, Sha256, Stage,
    grow::Change,
    real::right_drive,
    write::{self, Failure, Image},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE, SECURITY_IDENTIFICATION,
    },
    System::Ioctl::{FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_DISK_IS_WRITABLE, IOCTL_DISK_UPDATE_PROPERTIES},
};

/// The first line to the helper. The image follows it, uncompressed.
#[derive(Serialize, Deserialize)]
pub(super) struct Order {
    pub drive: DriveId,
    pub size: u64,
    pub sha256: Sha256,
    pub changes: Vec<Change>,
}

/// Each line from the helper.
#[derive(Serialize, Deserialize)]
pub(super) enum Answer {
    At(Stage, u64, u64),
    End(Result<(), Problem>),
}

pub(super) const PIPES: &str = r"\\.\pipe\booty-sd-writer-";

/// All that the helper program does. Returns its exit code.
pub fn helper(argument: Option<String>) -> i32 {
    i32::from(run(argument).is_err())
}

fn run(argument: Option<String>) -> io::Result<()> {
    let plain = |name: &String| name.bytes().all(|b| b.is_ascii_alphanumeric());
    let name = argument.filter(plain).ok_or(io::ErrorKind::InvalidInput)?;
    // The other end may see who we are, but not act with our rights.
    let mut options = File::options();
    options.security_qos_flags(SECURITY_IDENTIFICATION);
    let orders = options.clone().read(true).open(format!("{PIPES}{name}-to"))?;
    let mut orders = BufReader::with_capacity(1 << 20, orders);
    let mut answers = options.write(true).open(format!("{PIPES}{name}-from"))?;
    let mut say = |answer: &Answer| {
        let line = serde_json::to_string(answer)? + "\n";
        answers.write_all(line.as_bytes())
    };

    let mut line = String::new();
    orders.read_line(&mut line)?;
    let order: Order = serde_json::from_str(&line)?;
    let end = write(&order, &mut orders, &mut |stage, done, total| {
        // The app closes its end to cancel.
        say(&Answer::At(stage, done, total)).map_err(|_| Problem::Canceled)
    });
    say(&Answer::End(end))
}

fn write(
    order: &Order,
    from: &mut dyn Read,
    report: &mut dyn FnMut(Stage, u64, u64) -> Result<(), Problem>,
) -> Result<(), Problem> {
    let number = number(&order.drive).ok_or(Problem::CardGone)?;
    let mut disk = open(&drive_path(number), FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)?;
    // Nothing is even closed on a drive that is not the right one.
    right_drive(&order.drive, about(&disk, number, &all_volumes()))?;
    // Held until the end, so nothing opens them again meanwhile.
    let _volumes = close_volumes(number)?;
    right_drive(&order.drive, about(&disk, number, &all_volumes()))?;
    control(&disk, IOCTL_DISK_IS_WRITABLE, &[], &mut []).map_err(meaning)?;

    let image = Image { from, size: order.size, sha256: order.sha256, changes: &order.changes };
    let end = write::write(&mut disk, order.drive.size, image, report);
    // Windows looks at the sections again. However it ended, the old ones are gone.
    let _ = control(&disk, IOCTL_DISK_UPDATE_PROPERTIES, &[], &mut []);
    match end {
        Ok(()) => Ok(()),
        Err(Failure::Other(problem)) => Err(problem),
        Err(Failure::Drive(error)) => {
            // The table of sections, which is part of it, has just been emptied. The count is what tells.
            let count = |id: &DriveId| id.insertion >> 32;
            let there = about(&disk, number, &[]).is_some_and(|now| count(&now.drive.id) == count(&order.drive));
            Err(if there { meaning(error) } else { Problem::CardGone })
        }
    }
}

fn open(path: &Path, flags: u32) -> Result<File, Problem> {
    let mut options = File::options();
    options.read(true).write(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).custom_flags(flags);
    options.open(path).map_err(meaning)
}

/// Locks each volume of a drive, which only works if no program has a file open there, and closes it. They stay locked
/// while what is returned is kept.
pub(super) fn close_volumes(number: u32) -> Result<Vec<File>, Problem> {
    let mut locked = Vec::new();
    for lies in all_volumes().into_iter().filter(|lies| lies.on.contains(&number)) {
        let volume = open(&device(&lies.volume), 0)?;
        // Virus scanners and the like let go after a moment.
        let mut tries = 0;
        while control(&volume, FSCTL_LOCK_VOLUME, &[], &mut []).is_err() {
            tries += 1;
            if tries == 25 {
                return Err(Problem::InUse);
            }
            thread::sleep(Duration::from_millis(200));
        }
        control(&volume, FSCTL_DISMOUNT_VOLUME, &[], &mut []).map_err(meaning)?;
        locked.push(volume);
    }
    Ok(locked)
}

fn meaning(error: io::Error) -> Problem {
    match error.raw_os_error() {
        // File or path not found, not ready, no such device, media changed, no media, not connected.
        Some(2 | 3 | 21 | 433 | 1110 | 1112 | 1167) => Problem::CardGone,
        Some(5) => Problem::NotAllowed,
        Some(19) => Problem::Locked,
        // Shared or locked by another program.
        Some(32 | 33) => Problem::InUse,
        _ => Problem::WriteFailed(error.to_string()),
    }
}
