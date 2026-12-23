//! What Windows knows of each drive.

use super::calls::{control, label, places, volumes, windows_folder};
use crate::{Drive, DriveId, Refusal, Volume, real::Found};
use std::{
    fs::File,
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE},
    System::Ioctl::{
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, IOCTL_STORAGE_CHECK_VERIFY2,
        IOCTL_STORAGE_QUERY_PROPERTY,
    },
};

/// Missing from `windows-sys`.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x56_0000;

/// Numbers Windows has for what a drive hangs on.
#[cfg(not(feature = "virtual-disks"))]
mod bus {
    const SCSI: u8 = 1;
    const USB: u8 = 7;
    const SD: u8 = 12;
    const MMC: u8 = 13;

    /// Readers built into laptops may say SCSI. Only what also says that its insides can be taken out counts.
    pub fn takes_sd_cards(bus: u8, removable: bool) -> bool {
        removable && [SCSI, USB, SD, MMC].contains(&bus)
    }
}

/// Tests write to disks that are files, and then to nothing else.
#[cfg(feature = "virtual-disks")]
mod bus {
    const FILE: u8 = 15;

    pub fn takes_sd_cards(bus: u8, _: bool) -> bool {
        bus == FILE
    }
}

/// A volume by its own name, `\\?\Volume{...}\`, and the drives it lies on.
pub(super) struct Lies {
    pub volume: PathBuf,
    pub on: Vec<u32>,
}

/// Without the right to read or write, which anyone may.
fn look(path: &Path) -> io::Result<File> {
    File::options().access_mode(0).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(path)
}

/// A volume's name as a device has no backslash at its end; with one it is the volume's top folder.
pub(super) fn device(volume: &Path) -> PathBuf {
    volume.to_string_lossy().trim_end_matches('\\').into()
}

pub(super) fn drive_path(number: u32) -> PathBuf {
    format!(r"\\.\PhysicalDrive{number}").into()
}

pub(super) fn number(id: &DriveId) -> Option<u32> {
    id.path.to_str()?.strip_prefix(r"\\.\PhysicalDrive")?.parse().ok()
}

fn number_at(bytes: &[u8], at: usize) -> u32 {
    let four = bytes.get(at..at + 4).and_then(|four| four.try_into().ok());
    four.map(u32::from_le_bytes).unwrap_or_default()
}

fn text_at(bytes: &[u8], at: u32) -> String {
    let text = if at == 0 { &[] } else { bytes.get(at as usize..).unwrap_or_default() };
    let text = text.split(|&b| b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(text).trim().to_string()
}

pub(super) fn all_volumes() -> Vec<Lies> {
    let drives = |volume: &Path| -> io::Result<Vec<u32>> {
        let mut answer = [0; 1024];
        control(&look(&device(volume))?, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut answer)?;
        // A count, then for each piece the drive's number, where it starts and how long it is.
        let count = number_at(&answer, 0) as usize;
        Ok((0..count.min(42)).map(|n| number_at(&answer, 8 + n * 24)).collect())
    };
    // Some lie on none, such as an empty DVD drive.
    volumes().into_iter().filter_map(|volume| Some(Lies { on: drives(&volume).ok()?, volume })).collect()
}

/// What is known of the drive behind an open handle. `None` if nothing is in it.
pub(super) fn about(drive: &File, number: u32, volumes: &[Lies]) -> Option<Found> {
    let mut geometry = [0; 256];
    control(drive, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut geometry).ok()?;
    let size = u64::from(number_at(&geometry, 24)) | u64::from(number_at(&geometry, 28)) << 32;
    let mut about = [0; 1024];
    // Twelve zeros ask for the description of the device.
    control(drive, IOCTL_STORAGE_QUERY_PROPERTY, &[0; 12], &mut about).ok()?;
    let (vendor, model) = (text_at(&about, number_at(&about, 12)), text_at(&about, number_at(&about, 16)));

    // How often something was put in, and the number in the table of sections: a reader that does not count is still
    // caught by the other.
    let (mut inserted, mut table) = ([0; 4], vec![0; 32 << 10]);
    control(drive, IOCTL_STORAGE_CHECK_VERIFY2, &[], &mut inserted).ok()?;
    let _ = control(drive, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], &mut table);
    let insertion = u64::from(u32::from_le_bytes(inserted)) << 32 | u64::from(number_at(&table, 8));

    let windows = windows_folder();
    let (mut shown, mut holds_system) = (Vec::new(), false);
    for lies in volumes.iter().filter(|lies| lies.on.contains(&number)) {
        let places = places(&lies.volume);
        // What a person plugs in gets a letter. A volume put in a folder, or spread over drives, is part of the computer.
        holds_system |= places.iter().any(|place| windows.starts_with(place) || place.as_os_str().len() > 3);
        holds_system |= lies.on.iter().any(|on| *on != number);
        shown.push(Volume { name: label(&lies.volume), mounted: places.into_iter().next() });
    }
    let refused = if holds_system {
        Some(Refusal::HoldsSystem)
    } else if !bus::takes_sd_cards(about[28], about[10] != 0) {
        Some(Refusal::NotRemovable)
    } else {
        None
    };
    let name = match format!("{vendor} {model}").trim() {
        "" => "SD card".into(),
        name => name.to_string(),
    };
    let serial = text_at(&about, number_at(&about, 24));
    let id = DriveId { path: drive_path(number), size, model, serial, insertion };
    Some(Found { drive: Drive { id, name, volumes: shown }, refused })
}

pub(super) fn all() -> Vec<Found> {
    let volumes = all_volumes();
    (0..64).filter_map(|number| about(&look(&drive_path(number)).ok()?, number, &volumes)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_runs_from_no_drive_that_is_offered() {
        let all = all();
        assert!(all.iter().any(|f| f.refused == Some(Refusal::HoldsSystem)), "{all:?}");
        let windows = windows_folder();
        for offered in all.iter().filter(|f| f.refused.is_none()) {
            assert!(offered.drive.volumes.iter().all(|v| v.mounted.as_ref().is_none_or(|p| !windows.starts_with(p))));
        }
    }

    #[test]
    fn names_are_read_inside_the_answer_only() {
        assert_eq!(text_at(b"....SD Reader  \0rest", 4), "SD Reader");
        assert_eq!((text_at(b"abc", 0), text_at(b"abc", 90)), (String::new(), String::new()));
        assert_eq!((number_at(&[1, 0, 0, 0, 9], 0), number_at(&[1, 0], 0)), (1, 0));
        let id = |path: &str| DriveId {
            path: path.into(),
            size: 0,
            model: String::new(),
            serial: String::new(),
            insertion: 0,
        };
        assert_eq!((number(&id(r"\\.\PhysicalDrive12")), number(&id(r"\\.\C:"))), (Some(12), None));
    }
}
