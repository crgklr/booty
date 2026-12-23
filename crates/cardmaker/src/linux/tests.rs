//! Which drives are offered, on pretended computers: folders that look like /sys, /proc and udev's notes.

use super::*;
use std::os::unix::fs::symlink;

struct Pretended {
    linux: Linux,
}

impl Pretended {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("booty-linux-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let new = Self { linux: Linux { root } };
        for (file, text) in [("proc/swaps", "Filename Type Size Used Priority"), ("proc/self/mountinfo", "")] {
            new.file(file, text);
        }
        fs::create_dir_all(new.linux.root.join("sys/block")).unwrap();
        new
    }

    fn file(&self, path: &str, text: &str) {
        let path = self.linux.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A disk with two sections, numbered `<major>:0` to `<major>:2`.
    fn disk(&self, name: &str, on: &str, major: u32, files: &[(&str, &str)]) {
        let home = format!("sys/devices/{on}/block/{name}");
        let (first, second) = if name.starts_with("sd") { ("1", "2") } else { ("p1", "p2") };
        for (file, text) in [("size", "62333952"), ("dev", &format!("{major}:0")), ("diskseq", "7"), ("removable", "0")]
        {
            self.file(&format!("{home}/{file}"), text);
        }
        for (part, number) in [(first, 1), (second, 2)] {
            self.file(&format!("{home}/{name}{part}/partition"), &number.to_string());
            self.file(&format!("{home}/{name}{part}/dev"), &format!("{major}:{number}"));
        }
        for (file, text) in files {
            self.file(&format!("{home}/{file}"), text);
        }
        symlink(self.linux.root.join(home), self.linux.root.join("sys/block").join(name)).unwrap();
    }

    fn mounts(&self, lines: &[&str]) {
        self.file("proc/self/mountinfo", &lines.join("\n"));
    }

    fn refused(&self, name: &str) -> Option<Refusal> {
        let found = self.linux.found().unwrap();
        found.into_iter().find(|f| f.drive.id.path == Path::new("/dev").join(name)).unwrap().refused
    }
}

impl Drop for Pretended {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.linux.root);
    }
}

const READER: &str = "pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/host0/target0:0:0/0:0:0:0";
const SLOT: &str = "pci0000:00/0000:00:1c.0/rtsx_pci_sdmmc.0/mmc_host/mmc0/mmc0:aaaa";
const INSIDE: &str = "pci0000:00/0000:00:17.0/ata1/host1/target1:0:0/1:0:0:0";

#[test]
fn sd_cards_are_offered_and_everything_else_is_not() {
    let pc = Pretended::new("kinds");
    pc.disk("sdb", READER, 8, &[("removable", "1"), ("device/vendor", "Generic"), ("device/model", "SD/MMC")]);
    pc.disk("mmcblk0", SLOT, 179, &[("device/type", "SD"), ("device/name", "SN32G"), ("device/serial", "0x1234")]);
    pc.disk("sda", INSIDE, 65, &[]);
    pc.disk("nvme0n1", "pci0000:00/0000:01:00.0/nvme/nvme0", 259, &[]);
    // Soldered in, as in small laptops.
    pc.disk("mmcblk1", "platform/mmc_host/mmc1/mmc1:0001", 180, &[("device/type", "MMC")]);
    // A backup drive on a cable is a computer's disk to the kernel, and to us.
    pc.disk("sdc", &READER.replace("1-2", "1-3"), 66, &[]);
    // Something inside that calls itself removable.
    pc.disk("sdd", &INSIDE.replace("ata1", "ata2"), 67, &[("removable", "1")]);
    pc.disk("loop0", "virtual", 7, &[("removable", "1")]);
    // A reader with nothing in it.
    pc.disk("sde", &READER.replace("1-2", "1-4"), 68, &[("removable", "1"), ("size", "0")]);

    let found = pc.linux.found().unwrap();
    let offered: Vec<_> = found.iter().filter(|f| f.refused.is_none()).map(|f| f.drive.name.as_str()).collect();
    assert_eq!(offered, ["SN32G", "Generic SD/MMC"]);
    assert_eq!(found.len(), 8);
    let slot = &found.iter().find(|f| f.drive.name == "SN32G").unwrap().drive.id;
    assert_eq!((slot.size, slot.serial.as_str(), slot.insertion), (62_333_952 * 512, "0x1234", 7));
}

#[test]
fn a_drive_in_use_by_the_computer_is_refused() {
    let pc = Pretended::new("system");
    pc.disk("sdb", READER, 8, &[("removable", "1")]);
    assert_eq!(pc.refused("sdb"), None);
    let person = "50 1 8:1 / /run/media/craig/PI-SYSTEM rw - vfat /dev/sdb1 rw";
    pc.mounts(&[person]);
    assert_eq!(pc.refused("sdb"), None);
    for system in [
        "1 0 8:2 / / rw - ext4 /dev/sdb2 rw",
        "1 0 8:0 / /run/live/medium ro - iso9660 /dev/sdb ro",
        "1 0 8:1 / /boot/efi rw - vfat /dev/sdb1 rw",
        "1 0 8:2 / /home rw - ext4 /dev/sdb2 rw",
        "1 0 8:2 / /mnt/backup rw - ext4 /dev/sdb2 rw",
        "1 0 8:2 / /run/mediaserver rw - ext4 /dev/sdb2 rw",
        // Btrfs has made-up numbers, and only its first drive is named.
        "1 0 0:44 /root / rw - btrfs /dev/sdb2 rw",
    ] {
        pc.mounts(&[person, system]);
        assert_eq!(pc.refused("sdb"), Some(Refusal::HoldsSystem), "{system}");
    }
    pc.mounts(&[]);
    pc.file("proc/swaps", "Filename Type Size Used Priority\n/dev/sdb2 partition 100 0 -2");
    assert_eq!(pc.refused("sdb"), Some(Refusal::HoldsSystem));
    pc.file("proc/swaps", "");
    assert_eq!(pc.refused("sdb"), None);
    pc.file("sys/block/sdb/sdb2/holders/dm-0/dev", "253:0");
    assert_eq!(pc.refused("sdb"), Some(Refusal::HoldsSystem));
}

#[test]
fn a_booty_sd_card_is_recognized() {
    let pc = Pretended::new("booty");
    pc.disk("sdb", READER, 8, &[("removable", "1")]);
    pc.file("run/udev/data/b8:0", "E:ID_SERIAL_SHORT=0123\nE:ID_FS_TYPE=");
    pc.file("run/udev/data/b8:1", "E:ID_FS_LABEL=PI-SYSTEM\nE:ID_FS_LABEL_ENC=PI-SYSTEM");
    pc.file("run/udev/data/b8:2", "E:ID_FS_LABEL=BOOTY_GAMES\nE:ID_FS_LABEL_ENC=BOOTY\\x20GAMES");
    pc.mounts(&["1 0 8:2 / /run/media/me/BOOTY\\040GAMES rw - vfat /dev/sdb2 rw"]);
    let drive = pc.linux.found().unwrap().remove(0).drive;
    assert!(drive.is_booty());
    assert_eq!(drive.id.serial, "0123");
    assert_eq!(drive.volumes[1].mounted, Some("/run/media/me/BOOTY GAMES".into()));
}

#[test]
fn another_sd_card_in_the_same_reader_is_not_the_one_picked() {
    let pc = Pretended::new("swapped");
    pc.disk("sdb", READER, 8, &[("removable", "1")]);
    let picked = pc.linux.found().unwrap().remove(0);
    let check = || right_drive(&picked.drive.id, pc.linux.found().unwrap().pop()).map(drop);
    assert_eq!(check(), Ok(()));
    // Same reader, same size: only the count of insertions tells.
    pc.file("sys/block/sdb/diskseq", "8");
    assert_eq!(check(), Err(Problem::CardChanged));
    pc.file("sys/block/sdb/diskseq", "7");
    pc.file("sys/block/sdb/size", "100");
    assert_eq!(check(), Err(Problem::CardChanged));
    pc.file("sys/block/sdb/size", "0");
    assert_eq!(check(), Err(Problem::CardGone));
}

#[test]
fn escaped_names_are_turned_back() {
    assert_eq!(unescape("a\\040b\\134c", "\\", 8), "a b\\c");
    assert_eq!(unescape("Caf\\xc3\\xa9\\x", "\\x", 16), "Café\\x");
    assert_eq!(unescape("\\é9", "\\", 8), "\\é9");
}
