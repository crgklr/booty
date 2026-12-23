//! Growing FAT32 with the power cut after every single write, judged by the standard checker.
//! Run through `./card.sh test`, which has the tools.

use booty_card::{Card, Report, SECTOR, State, grow, mark_clean};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    process::Command,
};

const SIGNATURE: u32 = 0xb007_1e5d;
const START: u64 = 8192;
const FIRST: u64 = 2_000_000;
/// Clusters left on the test card with its one game on it.
const FREE: u32 = 30_965;
/// Room in the file table for 8 GiB, so one test can meet the limit.
const CLUSTERS: u64 = 262_142;

/// Fails, as if the power went, instead of making write number `left`.
struct Cut {
    card: File,
    left: usize,
}

impl Card for Cut {
    fn sectors(&mut self) -> io::Result<u64> {
        self.card.sectors()
    }
    fn read(&mut self, at: u64) -> io::Result<[u8; SECTOR as usize]> {
        self.card.read(at)
    }
    fn write(&mut self, at: u64, data: &[u8; SECTOR as usize]) -> io::Result<()> {
        if self.left == 0 {
            return Err(io::Error::other("power cut"));
        }
        self.left -= 1;
        self.card.write(at, data)
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("booty-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// A card of `sectors` with BOOTY on it, holding one file.
    fn card(&self, sectors: u64) -> PathBuf {
        let (shared, path) = (self.0.join("shared"), self.0.join("card"));
        for old in [&shared, &path] {
            let _ = fs::remove_file(old);
        }
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/old-shared.sh");
        run(Command::new(script).arg(&shared).args([FIRST, CLUSTERS, START].map(|n| n.to_string())));
        let game = self.0.join("game");
        fs::write(&game, vec![7; 3_000_000]).unwrap();
        run(Command::new("mcopy").arg("-i").arg(&shared).arg(&game).arg("::game.bin"));

        let card = File::create(&path).unwrap();
        card.set_len(sectors * SECTOR).unwrap();
        let mut table = [0; SECTOR as usize];
        table[440..444].copy_from_slice(&SIGNATURE.to_le_bytes());
        let entry = &mut table[462..478];
        entry[4] = 0x0c;
        entry[8..12].copy_from_slice(&(START as u32).to_le_bytes());
        entry[12..16].copy_from_slice(&(FIRST as u32).to_le_bytes());
        table[510..].copy_from_slice(&[0x55, 0xaa]);
        card.write_all_at(&table, 0).unwrap();
        run(Command::new("dd").arg(format!("if={}", shared.display())).arg(format!("of={}", path.display())).args([
            "bs=1M",
            "seek=4",
            "conv=notrunc,sparse",
            "count=20",
            "status=none",
        ]));
        path
    }

    /// BOOTY as a file of its own, as a computer sees the partition. Checks it, and that the game is whole.
    fn check(&self, card: &Path, report: &Report) {
        let alone = self.0.join("alone");
        // Everything these tests put in BOOTY is in its first 20 MiB.
        run(Command::new("dd").arg(format!("if={}", card.display())).arg(format!("of={}", alone.display())).args([
            "bs=1M",
            "skip=4",
            "count=20",
            "status=none",
        ]));
        OpenOptions::new().write(true).open(&alone).unwrap().set_len(report.sectors * SECTOR).unwrap();
        run(Command::new("fsck.vfat").arg("-n").arg(&alone));
        let back = self.0.join("back");
        run(Command::new("mcopy").arg("-n").arg("-o").arg("-i").arg(&alone).arg("::game.bin").arg(&back));
        assert_eq!(fs::read(&back).unwrap(), vec![7; 3_000_000]);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(command: &mut Command) {
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "{command:?}\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn open(path: &Path) -> File {
    OpenOptions::new().read(true).write(true).open(path).unwrap()
}

/// The size BOOTY itself says it is.
fn says(path: &Path) -> u64 {
    let first = open(path).read(START).unwrap();
    u64::from(u32::from_le_bytes(first[32..36].try_into().unwrap()))
}

#[test]
fn a_cut_after_any_write_loses_nothing_and_the_next_start_finishes() {
    let scratch = Scratch::new("cut");
    let whole = 8_000_000 / 8192 * 8192 - START;
    let mut cuts = 0;
    for left in 0.. {
        let path = scratch.card(8_000_000);
        // As a computer leaves it: the free space has been counted.
        for info in [1, 7] {
            open(&path).write_all_at(&FREE.to_le_bytes(), (START + info) * SECTOR + 488).unwrap();
        }
        let cut = grow(&mut Cut { card: open(&path), left }, SIGNATURE);
        let table = open(&path).read(0).unwrap();
        let sectors = u64::from(u32::from_le_bytes(table[474..478].try_into().unwrap()));
        assert!(says(&path) <= sectors, "BOOTY is never longer than its partition");
        scratch.check(&path, &Report { start: START, sectors, grown: false, exfat: false, state: State::Clean });

        let done = grow(&mut open(&path), SIGNATURE).unwrap();
        assert_eq!((done.sectors, says(&path)), (whole, whole));
        scratch.check(&path, &done);
        let again = grow(&mut Cut { card: open(&path), left: 0 }, SIGNATURE).unwrap();
        assert!(!again.grown, "nothing is written once it fits");
        if cut.is_ok() {
            break;
        }
        cuts += 1;
    }
    assert_eq!(cuts, 5, "partition table, two free counts, spare, first sector");
}

#[test]
fn a_card_bigger_than_the_file_table_is_filled_to_the_limit() {
    let scratch = Scratch::new("limit");
    let path = scratch.card(40_000_000);
    let done = grow(&mut open(&path), SIGNATURE).unwrap();
    assert_eq!(done.sectors, 8192 + 2 * 2048 + CLUSTERS * 64);
    scratch.check(&path, &done);
}

#[test]
fn a_card_that_is_too_small_is_left_alone() {
    let scratch = Scratch::new("small");
    let path = scratch.card(1_500_000);
    assert!(!grow(&mut Cut { card: open(&path), left: 0 }, SIGNATURE).unwrap().grown);
}

#[test]
fn anything_that_is_not_a_booty_card_is_left_alone() {
    let scratch = Scratch::new("other");
    let path = scratch.card(8_000_000);
    assert!(grow(&mut Cut { card: open(&path), left: 0 }, 1).is_err());

    // The owner formatted the section as something else.
    open(&path).write_all_at(b"EXFAT   ", START * SECTOR + 3).unwrap();
    open(&path).write_all_at(&[0; 8], START * SECTOR + 82).unwrap();
    let report = grow(&mut Cut { card: open(&path), left: 0 }, SIGNATURE).unwrap();
    assert_eq!((report.state, report.grown), (State::Other, false));

    fs::write(scratch.0.join("empty"), [0; 4096]).unwrap();
    assert!(grow(&mut open(&scratch.0.join("empty")), SIGNATURE).is_err());
}

#[test]
fn both_kinds_of_dirty_mark_are_seen_and_cleared() {
    let scratch = Scratch::new("dirty");
    for (at, value) in [(START * SECTOR + 65, 1), ((START + 8192) * SECTOR + 7, 0x07)] {
        let path = scratch.card(8_000_000);
        open(&path).write_all_at(&[value], at).unwrap();
        assert_eq!(grow(&mut open(&path), SIGNATURE).unwrap().state, State::Dirty);
        mark_clean(&mut open(&path), SIGNATURE).unwrap();
        assert_eq!(grow(&mut open(&path), SIGNATURE).unwrap().state, State::Clean);
    }
}
