//! macOS: what is there is asked of `ioreg` and `diskutil`. When opening the drive needs permission, the system's own
//! `authopen` asks the person and hands over the open drive.

use crate::{
    Drive, DriveId, Problem, Refusal, Stage, Volume,
    fit::Fitted,
    job::Reporter,
    real::{Computer, Found, right_drive},
    write::{self, Failure, Image},
};
use rustix::{
    fs::{fstat, stat},
    io::{FdFlags, fcntl_setfd},
    net::{
        AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SocketFlags, SocketType, recvmsg,
        socketpair,
    },
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{self, IoSliceMut},
    mem::MaybeUninit,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

pub(crate) struct Mac;

pub(crate) fn this_computer() -> Mac {
    Mac
}

/// Where the drives a person plugs in are opened. A drive open anywhere else is part of the computer.
const FOR_PEOPLE: &str = "/Volumes/";

/// From `ioreg`, for every disk and every section.
#[derive(Deserialize)]
struct Media {
    #[serde(rename = "BSD Name", default)]
    name: String,
    #[serde(rename = "IORegistryEntryID", default)]
    id: u64,
    #[serde(rename = "Whole", default)]
    whole: bool,
    #[serde(rename = "Removable", default)]
    removable: bool,
    #[serde(rename = "Writable", default)]
    writable: bool,
    #[serde(rename = "Size", default)]
    size: u64,
}

/// From `diskutil list`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct List {
    all_disks_and_partitions: Vec<Disk>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Disk {
    #[serde(flatten)]
    itself: Section,
    #[serde(default)]
    partitions: Vec<Section>,
    #[serde(rename = "APFSVolumes", default)]
    apfs_volumes: Vec<Section>,
    #[serde(rename = "APFSPhysicalStores", default)]
    apfs_stores: Vec<Section>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Section {
    device_identifier: String,
    #[serde(default)]
    volume_name: String,
    mount_point: Option<PathBuf>,
}

/// From `diskutil info`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Info {
    #[serde(default)]
    bus_protocol: String,
    #[serde(default)]
    media_name: String,
    #[serde(default)]
    virtual_or_physical: String,
}

impl Info {
    #[cfg(not(feature = "virtual-disks"))]
    fn takes_sd_cards(&self) -> bool {
        matches!(self.bus_protocol.as_str(), "USB" | "Secure Digital") && self.virtual_or_physical != "Virtual"
    }

    /// Tests write to disk images, and then to nothing else.
    #[cfg(feature = "virtual-disks")]
    fn takes_sd_cards(&self) -> bool {
        self.bus_protocol == "Disk Image" && self.virtual_or_physical != "Physical"
    }
}

fn ask<T: DeserializeOwned>(program: &str, arguments: &[&str]) -> Result<T, Problem> {
    let missing = |e: String| Problem::PartMissing(format!("{program} ({e})"));
    let answer =
        Command::new(program).args(arguments).stdin(Stdio::null()).output().map_err(|e| missing(e.to_string()))?;
    plist::from_bytes(&answer.stdout).map_err(|e| missing(e.to_string()))
}

/// `disk4`, from `disk4s2` or `disk4s2s1`.
fn whole(section: &str) -> &str {
    let digits = section.strip_prefix("disk").and_then(|rest| rest.find('s'));
    digits.map_or(section, |end| &section[..end + "disk".len()])
}

fn name_of(path: &Path) -> &str {
    path.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

fn in_system(section: &Section) -> bool {
    section.mount_point.as_ref().is_some_and(|place| !place.starts_with(FOR_PEOPLE))
}

/// The sections of each disk that has any, and the disks the computer runs from.
fn sections(list: List) -> (Vec<(String, Vec<Section>)>, Vec<String>) {
    let (mut volumes, mut system) = (Vec::new(), Vec::new());
    for disk in list.all_disks_and_partitions {
        let name = disk.itself.device_identifier.clone();
        let own: Vec<_> = std::iter::once(disk.itself).chain(disk.partitions).collect();
        if own.iter().chain(&disk.apfs_volumes).any(in_system) {
            system.push(name.clone());
            // Such a disk is made up: it lies in a section of a real one.
            system.extend(disk.apfs_stores.iter().map(|store| whole(&store.device_identifier).to_string()));
        }
        let shown = |s: &Section| s.device_identifier != name || !s.volume_name.is_empty();
        volumes.push((name.clone(), own.into_iter().filter(shown).collect()));
    }
    (volumes, system)
}

/// Closes a drive. The system itself looks into a drive it has just opened, and lets go of it after a moment.
fn let_go(how: &str, name: &str) -> bool {
    (0..4).any(|n| {
        thread::sleep(Duration::from_secs(n));
        diskutil(&[how, name])
    })
}

fn diskutil(arguments: &[&str]) -> bool {
    let run = Command::new("/usr/sbin/diskutil").args(arguments).stdin(Stdio::null()).output();
    // It names the program that holds the drive, which the tests' output should tell.
    #[cfg(feature = "virtual-disks")]
    if let Ok(done) = &run
        && !done.status.success()
    {
        let said = [&done.stdout[..], &done.stderr].concat();
        println!("{arguments:?}: {}", String::from_utf8_lossy(&said));
    }
    run.is_ok_and(|done| done.status.success())
}

impl Mac {
    fn still_there(&self, id: &DriveId) -> bool {
        thread::sleep(Duration::from_secs(1));
        self.found().is_ok_and(|found| found.iter().any(|f| f.drive.id == *id))
    }

    fn media(&self) -> Result<Vec<Media>, Problem> {
        ask("/usr/sbin/ioreg", &["-r", "-c", "IOMedia", "-d", "1", "-a"])
    }
}

impl Computer for Mac {
    fn found(&self) -> Result<Vec<Found>, Problem> {
        let (mut volumes, system) = sections(ask("/usr/sbin/diskutil", &["list", "-plist"])?);
        let mut found = Vec::new();
        for media in self.media()?.into_iter().filter(|m| m.whole && m.size > 0) {
            // Gone since: it is simply not there.
            let Ok(info) = ask::<Info>("/usr/sbin/diskutil", &["info", "-plist", &media.name]) else { continue };
            let refused = if system.contains(&media.name) {
                Some(Refusal::HoldsSystem)
            } else if !media.removable || !info.takes_sd_cards() {
                Some(Refusal::NotRemovable)
            } else {
                None
            };
            let own = volumes.iter_mut().find(|(disk, _)| *disk == media.name).map(|(_, own)| std::mem::take(own));
            let volumes = own.unwrap_or_default();
            let volumes = volumes.into_iter().map(|v| Volume { name: v.volume_name, mounted: v.mount_point }).collect();
            let id = DriveId {
                path: Path::new("/dev").join(&media.name),
                size: media.size,
                model: info.media_name.clone(),
                serial: String::new(),
                insertion: media.id,
            };
            let name = if info.media_name.is_empty() { "SD card".into() } else { info.media_name };
            found.push(Found { drive: Drive { id, name, volumes }, refused });
        }
        Ok(found)
    }

    fn sign(&self) -> Option<String> {
        let names = |folder: &str, start: &str| -> Vec<String> {
            let names = fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned());
            let mut names: Vec<_> = names.filter(|name| name.starts_with(start)).collect();
            names.sort();
            names
        };
        // A new disk gets a new file in /dev, even if its name was used before.
        let made = |name: &String| fs::metadata(Path::new("/dev").join(name)).and_then(|m| m.created()).ok();
        let disks: Vec<_> = names("/dev", "disk").into_iter().map(|name| (made(&name), name)).collect();
        Some(format!("{disks:?} {:?}", names(FOR_PEOPLE, "")))
    }

    fn write(&self, id: &DriveId, image: &Path, fitted: &Fitted, report: &mut Reporter) -> Result<(), Problem> {
        let name = name_of(&id.path);
        if self.media()?.iter().any(|m| m.name == name && !m.writable) {
            return Err(Problem::Locked);
        }
        if !let_go("unmountDisk", name) {
            return Err(if self.still_there(id) { Problem::InUse } else { Problem::CardGone });
        }
        // The raw one goes past the system's memory.
        let raw = Path::new("/dev").join(format!("r{name}"));
        let mut disk = open(&raw)?;

        let same = fstat(&disk).is_ok_and(|open| stat(&raw).is_ok_and(|named| open.st_rdev == named.st_rdev));
        let now = self.found()?.into_iter().find(|f| same && f.drive.id.path == id.path);
        right_drive(id, now)?;
        let mut from = fitted.open(image)?;
        let image = Image { from: &mut from, size: fitted.size, sha256: fitted.sha256 };
        let end = write::write(&mut disk, id.size, image, &mut |stage, done, total| report.at(stage, done, total));
        drop(disk);
        match end {
            Ok(()) => {
                // It does so by itself as well, a little later. This waits until it has.
                report.at(Stage::Opening, 0, 0)?;
                diskutil(&["mountDisk", name]);
                Ok(())
            }
            Err(Failure::Other(problem)) => Err(problem),
            Err(Failure::Drive(_)) if !self.still_there(id) => Err(Problem::CardGone),
            Err(Failure::Drive(error)) => Err(Problem::WriteFailed(error.to_string())),
        }
    }

    fn mount(&self, drive: &Drive, volume: usize) -> Result<PathBuf, Problem> {
        let name = name_of(&drive.id.path);
        let section = || -> Result<Section, Problem> {
            let (volumes, _) = sections(ask("/usr/sbin/diskutil", &["list", "-plist"])?);
            let own = volumes.into_iter().find(|(disk, _)| disk == name).map(|(_, own)| own).unwrap_or_default();
            own.into_iter().nth(volume).ok_or(Problem::CardGone)
        };
        diskutil(&["mount", &section()?.device_identifier]);
        section()?.mount_point.ok_or(Problem::NotOpened)
    }

    fn eject(&self, drive: &Drive) -> Result<(), Problem> {
        if let_go("eject", name_of(&drive.id.path)) {
            Ok(())
        } else {
            Err(if self.still_there(&drive.id) { Problem::InUse } else { Problem::CardGone })
        }
    }
}

fn open(raw: &Path) -> Result<File, Problem> {
    match File::options().read(true).write(true).open(raw) {
        Ok(disk) => Ok(disk),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => open_with_permission(raw),
        Err(e) if e.kind() == io::ErrorKind::ResourceBusy => Err(Problem::InUse),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Problem::CardGone),
        Err(e) if e.kind() == io::ErrorKind::ReadOnlyFilesystem => Err(Problem::Locked),
        Err(e) => Err(Problem::WriteFailed(e.to_string())),
    }
}

/// `authopen` asks for a password, opens the drive and sends it back over the socket that is its output.
fn open_with_permission(raw: &Path) -> Result<File, Problem> {
    const READ_AND_WRITE: &str = "2";
    let failed = |e: io::Error| Problem::PartMissing(format!("authopen ({e})"));
    let (ours, theirs) = socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
        .map_err(|e| failed(e.into()))?;
    fcntl_setfd(&ours, FdFlags::CLOEXEC).map_err(|e| failed(e.into()))?;
    // The command holds the other end too. It is gone at the end of this statement, so a refusal reads as the end.
    let mut child = Command::new("/usr/libexec/authopen")
        .args(["-stdoutpipe", "-o", READ_AND_WRITE])
        .arg(raw)
        .stdin(Stdio::null())
        .stdout(Stdio::from(theirs))
        .spawn()
        .map_err(failed)?;

    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0; 64];
    let received = recvmsg(&ours, &mut [IoSliceMut::new(&mut byte)], &mut control, RecvFlags::empty());
    let handed = control.drain().find_map(|message| match message {
        RecvAncillaryMessage::ScmRights(mut files) => files.next(),
        _ => None,
    });
    let _ = child.wait();
    match (received, handed) {
        (Ok(_), Some(disk)) => Ok(File::from(disk)),
        _ => Err(Problem::NotAllowed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_belongs_to_its_disk() {
        for (section, disk) in [("disk4s2", "disk4"), ("disk12", "disk12"), ("disk3s1s1", "disk3"), ("", "")] {
            assert_eq!(whole(section), disk);
        }
    }

    #[test]
    fn the_disk_under_the_system_is_known() {
        let list = r#"<plist version="1.0"><dict><key>AllDisksAndPartitions</key><array>
            <dict><key>DeviceIdentifier</key><string>disk4</string><key>Partitions</key><array>
                <dict><key>DeviceIdentifier</key><string>disk4s2</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk5</string>
                <key>APFSPhysicalStores</key><array><dict><key>DeviceIdentifier</key><string>disk4s2</string></dict></array>
                <key>APFSVolumes</key><array><dict><key>DeviceIdentifier</key><string>disk5s1</string>
                    <key>MountPoint</key><string>/</string></dict></array></dict>
            <dict><key>DeviceIdentifier</key><string>disk6</string><key>Partitions</key><array>
                <dict><key>DeviceIdentifier</key><string>disk6s1</string><key>VolumeName</key><string>PHOTOS</string>
                    <key>MountPoint</key><string>/Volumes/PHOTOS</string></dict></array></dict>
            </array></dict></plist>"#;
        let (volumes, system) = sections(plist::from_bytes(list.as_bytes()).unwrap());
        assert_eq!(system, ["disk5", "disk4"]);
        assert_eq!(volumes[2].1[0].volume_name, "PHOTOS");
    }

    #[test]
    fn this_mac_runs_from_no_drive_that_is_offered() {
        let found = Mac.found().unwrap();
        assert!(found.iter().any(|f| f.refused == Some(Refusal::HoldsSystem)));
        for offered in found.iter().filter(|f| f.refused.is_none()) {
            assert!(offered.drive.volumes.iter().all(|v| v.mounted.as_ref().is_none_or(|p| p.starts_with(FOR_PEOPLE))));
        }
    }
}
