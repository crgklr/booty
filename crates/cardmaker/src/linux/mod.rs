//! Linux: what is there is read from /sys, /proc and udev's notes. Closing, opening and ejecting is asked of udisks2,
//! which asks the person when that is needed and hands over the open drive.

mod udisks;

use crate::{
    Drive, DriveId, Problem, Refusal, Volume, file,
    grow::Inside,
    job::Reporter,
    real::{Computer, Found, right_drive},
    write::{self, Failure, Image},
};
use rustix::fs::{OFlags, fstat, major, minor};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File},
    os::{fd::OwnedFd as StdFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use udisks::{Udisks, no_options};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, Value};

pub(crate) struct Linux {
    /// `/`, except in tests.
    root: PathBuf,
}

pub(crate) fn this_computer() -> Linux {
    Linux { root: "/".into() }
}

/// Where desktops open the drives a person plugs in. A drive open anywhere else is part of the computer.
const FOR_PEOPLE: [&str; 2] = ["/run/media/", "/media/"];

struct Mount {
    /// `8:17`
    device: String,
    /// `sdb1`, when it says so.
    source: String,
    place: PathBuf,
}

impl Linux {
    fn read(&self, path: impl AsRef<Path>) -> String {
        let bytes = fs::read(self.root.join(path)).unwrap_or_default();
        String::from_utf8_lossy(&bytes).trim().to_string()
    }

    fn mounts(&self) -> Vec<Mount> {
        let mount = |line: &str| {
            let (left, right) = line.split_once(" - ")?;
            let left: Vec<_> = left.split(' ').collect();
            let source = plain(right.split(' ').nth(1)?);
            let source = fs::canonicalize(&source).unwrap_or(source);
            Some(Mount {
                device: left.get(2)?.to_string(),
                source: source.strip_prefix("/dev").unwrap_or(Path::new("")).to_string_lossy().into_owned(),
                place: plain(left.get(4)?),
            })
        };
        self.read("proc/self/mountinfo").lines().filter_map(mount).collect()
    }

    /// What is known of the disk `/sys/block/<name>`, and the device of each of its volumes. `None` if it is not there or
    /// empty.
    fn look_at(&self, name: &str, mounts: &[Mount]) -> Option<(Found, Vec<PathBuf>)> {
        let sys = Path::new("sys/block").join(name);
        let read = |file: &str| self.read(sys.join(file));
        // Always counted in 512, whatever the drive's own blocks are.
        let size = read("size").parse::<u64>().ok()? * 512;
        if size == 0 {
            return None;
        }
        let hardware = fs::canonicalize(self.root.join(&sys)).ok()?;
        let on_usb = hardware.components().any(|part| part.as_os_str().as_bytes().starts_with(b"usb"));
        // A slot for SD cards does not call itself removable. Storage soldered in looks the same but for its type.
        let removable = on_usb && read("removable") == "1" || read("device/type") == "SD";

        let mut parts: Vec<_> = fs::read_dir(self.root.join(&sys))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|part| part.starts_with(name) && self.root.join(&sys).join(part).join("partition").exists())
            .collect();
        parts.sort_by_key(|part| (part.len(), part.clone()));
        let swaps = self.read("proc/swaps");
        let (mut volumes, mut devices, mut in_system) = (Vec::new(), Vec::new(), false);
        for part in std::iter::once(name).chain(parts.iter().map(String::as_str)) {
            let folder = if part == name { sys.clone() } else { sys.join(part) };
            let device = self.read(folder.join("dev"));
            let places: Vec<_> =
                mounts.iter().filter(|m| m.device == device || m.source == part).map(|m| m.place.clone()).collect();
            in_system |= places
                .iter()
                .any(|p| !FOR_PEOPLE.iter().any(|open| p.as_os_str().as_bytes().starts_with(open.as_bytes())));
            in_system |= swaps.lines().any(|line| line.split_whitespace().next() == Some(&format!("/dev/{part}")));
            // An encrypted or joined volume is built on it, and what that is used for is not looked into.
            in_system |= fs::read_dir(self.root.join(&folder).join("holders")).is_ok_and(|mut h| h.next().is_some());
            let label = self.udev(&device, "ID_FS_LABEL_ENC");
            if part != name || !label.is_empty() || !places.is_empty() {
                volumes.push(Volume { name: unescape(&label, "\\x", 16), mounted: places.into_iter().next() });
                devices.push(Path::new("/dev").join(part));
            }
        }

        let whole = read("dev");
        let model = match read("device/model") {
            // SD slots have a name instead.
            model if model.is_empty() => read("device/name"),
            model => model,
        };
        let serial = match self.udev(&whole, "ID_SERIAL_SHORT") {
            serial if serial.is_empty() => read("device/serial"),
            serial => serial,
        };
        let vendor = read("device/vendor");
        // SD slots give a number there.
        let name_shown =
            if vendor.starts_with("0x") { model.clone() } else { format!("{vendor} {model}").trim().to_string() };
        let id = DriveId {
            path: Path::new("/dev").join(name),
            size,
            model,
            serial,
            insertion: read("diskseq").parse().unwrap_or(0),
        };
        let refused = if in_system {
            Some(Refusal::HoldsSystem)
        } else if !removable {
            Some(Refusal::NotRemovable)
        } else {
            None
        };
        let name = if name_shown.is_empty() { "SD card".into() } else { name_shown };
        Some((Found { drive: Drive { id, name, volumes }, refused }, devices))
    }

    /// One of udev's notes about a device, given as `8:17`.
    fn udev(&self, device: &str, key: &str) -> String {
        let notes = self.read(format!("run/udev/data/b{device}"));
        let find = |line: &str| Some(line.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('=')?.to_string());
        notes.lines().find_map(find).unwrap_or_default()
    }

    /// The drive behind an open file, whatever its name is by now.
    fn behind(&self, open: &File) -> Option<Found> {
        let device = fstat(open).ok()?.st_rdev;
        let link = self.root.join(format!("sys/dev/block/{}:{}", major(device), minor(device)));
        let sys = fs::canonicalize(link).ok()?;
        self.look_at(sys.file_name()?.to_str()?, &self.mounts()).map(|(found, _)| found)
    }

    fn still_there(&self, id: &DriveId) -> bool {
        // The kernel looks into a card reader every two seconds.
        thread::sleep(Duration::from_secs(3));
        let now = id.path.file_name().and_then(OsStr::to_str).and_then(|name| self.look_at(name, &self.mounts()));
        now.is_some_and(|(now, _)| now.drive.id == *id)
    }
}

impl Computer for Linux {
    fn found(&self) -> Result<Vec<Found>, Problem> {
        let mounts = self.mounts();
        let blocks =
            fs::read_dir(self.root.join("sys/block")).map_err(|e| Problem::PartMissing(format!("/sys ({e})")))?;
        let mut names: Vec<_> = blocks.flatten().map(|b| b.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names.iter().filter_map(|name| self.look_at(name, &mounts)).map(|(found, _)| found).collect())
    }

    fn write(&self, id: &DriveId, image: &Path, inside: &Inside, report: &mut Reporter) -> Result<(), Problem> {
        let udisks = Udisks::new()?;
        if self.read(Path::new("sys/block").join(id.path.file_name().unwrap_or_default()).join("ro")) == "1" {
            return Err(Problem::Locked);
        }
        self.unmount_all(&udisks, id)?;
        // Nobody else may have it open, and nothing is kept back in memory.
        let flags = (OFlags::EXCL | OFlags::DIRECT | OFlags::CLOEXEC).bits() as i32;
        let options = HashMap::from([("flags", Value::from(flags))]);
        let block = udisks.object(&id.path)?;
        let answer = udisks.call(&block, "Block", "OpenDevice", &("rw", options))?;
        let open: OwnedFd = answer.body().deserialize().map_err(|e| Problem::WriteFailed(e.to_string()))?;
        let mut disk = File::from(StdFd::from(open));

        right_drive(id, self.behind(&disk))?;
        let mut from = file::uncompressed(image)?;
        let image = Image { from: &mut from, size: inside.size, sha256: inside.sha256, changes: &inside.changes };
        let end = write::write(&mut disk, id.size, image, &mut |stage, done, total| report.at(stage, done, total));
        drop(disk);
        match end {
            Ok(()) => {
                self.show_sections(&udisks, &block, id);
                Ok(())
            }
            Err(Failure::Other(problem)) => Err(problem),
            Err(Failure::Drive(_)) if !self.still_there(id) => Err(Problem::CardGone),
            Err(Failure::Drive(error)) => Err(Problem::WriteFailed(error.to_string())),
        }
    }

    fn mount(&self, drive: &Drive, volume: usize) -> Result<PathBuf, Problem> {
        let udisks = Udisks::new()?;
        let name = drive.id.path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        let (_, devices) = self.look_at(name, &self.mounts()).ok_or(Problem::CardGone)?;
        let device = devices.get(volume).ok_or(Problem::CardGone)?;
        let answer = udisks.call(&udisks.object(device)?, "Filesystem", "Mount", &(no_options(),))?;
        answer.body().deserialize::<String>().map(PathBuf::from).map_err(|e| Problem::WriteFailed(e.to_string()))
    }

    fn eject(&self, drive: &Drive) -> Result<(), Problem> {
        let udisks = Udisks::new()?;
        self.unmount_all(&udisks, &drive.id)?;
        // Once all is closed the SD card can be taken out. A reader that can also let go of it is asked to.
        let block = udisks.object(&drive.id.path)?;
        if let Some(path) = udisks.drive(&block) {
            let _ = udisks.call(&path, "Drive", "Eject", &(no_options(),));
        }
        Ok(())
    }
}

impl Linux {
    /// The system looks for the new sections when the drive is closed, but only once, and in vain if another program is
    /// looking at the drive just then. So it is asked until they are there.
    fn show_sections(&self, udisks: &Udisks, block: &OwnedObjectPath, id: &DriveId) {
        let name = id.path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        for _ in 0..20 {
            let _ = udisks.call(block, "Block", "Rescan", &(no_options(),));
            if self.look_at(name, &self.mounts()).is_none_or(|(found, _)| !found.drive.volumes.is_empty()) {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    fn unmount_all(&self, udisks: &Udisks, id: &DriveId) -> Result<(), Problem> {
        // A volume can be open in more than one place.
        for _ in 0..10 {
            let name = id.path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            let (found, devices) = self.look_at(name, &self.mounts()).ok_or(Problem::CardGone)?;
            let drive = right_drive(id, Some(found))?;
            let Some(open) = drive.volumes.iter().position(|v| v.mounted.is_some()) else { return Ok(()) };
            udisks.call(&udisks.object(&devices[open])?, "Filesystem", "Unmount", &(no_options(),))?;
        }
        Err(Problem::InUse)
    }
}

/// A path as the kernel writes it in /proc, where a space is `\040`.
fn plain(path: &str) -> PathBuf {
    unescape(path, "\\", 8).into()
}

/// Turns back characters written as `lead` and their number in `base`.
fn unescape(text: &str, lead: &str, base: u32) -> String {
    let digits = if base == 8 { 3 } else { 2 };
    let mut parts = text.split(lead);
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        match part.get(..digits).and_then(|number| u8::from_str_radix(number, base).ok()) {
            Some(byte) => {
                bytes.push(byte);
                bytes.extend(&part.as_bytes()[digits..]);
            }
            None => bytes.extend([lead, part].concat().as_bytes()),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests;
