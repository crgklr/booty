//! exFAT BOOTY GAMES after it was pulled out of a computer too early, repaired with the commands card-start uses.
//! Run through `./card.sh test`, which has the tools.

use booty_card::{
    Card, SECTOR, State,
    exfat::{self, Content, ExFat, Node},
    grow, log, mark_clean,
};
use std::{
    fs::{self, File},
    os::unix::fs::FileExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

const SIGNATURE: u32 = 0xb007_1e5d;
const START: u64 = 8192;
const SECTORS: u64 = 1 << 17;
const KEPT: &[&str] = &["Games", "kept.bin"];
const HURT: &[&str] = &["Games", "hurt.bin"];

fn game(n: u32) -> Vec<u8> {
    (0..3_000_000 + n).map(|at| (at / 5 + n) as u8).collect()
}

/// BOOTY GAMES as a file, and the same as a card, which `booty-card` works on.
struct Test {
    path: PathBuf,
    card: File,
}

impl Test {
    fn new(name: &str) -> Self {
        let file = |name, n| Node::new(name, Content::File(game(n)), 0).unwrap();
        let games = Node::new("Games", Content::Folder(vec![file("hurt.bin", 1), file("kept.bin", 2)]), 0).unwrap();
        let path = std::env::temp_dir().join(format!("booty-repair-{name}-{}", std::process::id()));
        let card = File::options().create(true).truncate(true).read(true).write(true).open(&path).unwrap();
        card.set_len((START + SECTORS) * SECTOR).unwrap();
        let mut table = [0; SECTOR as usize];
        table[440..444].copy_from_slice(&SIGNATURE.to_le_bytes());
        table[466] = 7;
        table[470..474].copy_from_slice(&(START as u32).to_le_bytes());
        table[474..478].copy_from_slice(&(SECTORS as u32).to_le_bytes());
        table[510..].copy_from_slice(&[0x55, 0xaa]);
        card.write_all_at(&table, 0).unwrap();
        let made = exfat::make(START, SECTORS, &[games, log::folder(0)]).unwrap();
        card.write_all_at(&made, START * SECTOR).unwrap();
        Self { path, card }
    }

    fn change(&self, at: u64, with: impl Fn(u8) -> u8) {
        let mut byte = [0];
        self.card.read_exact_at(&mut byte, at).unwrap();
        self.card.write_all_at(&[with(byte[0])], at).unwrap();
    }

    fn mark(&self) {
        self.change(START * SECTOR + 106, |flags| flags | 2);
    }

    fn state(&mut self) -> State {
        let report = grow(&mut self.card, SIGNATURE).unwrap();
        assert!(report.exfat && !report.grown);
        report.state
    }

    fn number(&self, at: u64) -> u64 {
        let mut number = [0; 4];
        self.card.read_exact_at(&mut number, START * SECTOR + at).unwrap();
        u32::from_le_bytes(number).into()
    }

    /// The entries of a file, found by its name's first letters: where the first of them is.
    fn entries(&self, name: &str) -> u64 {
        let mut bytes = vec![0; 24 << 20];
        self.card.read_exact_at(&mut bytes, START * SECTOR).unwrap();
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let at = bytes.chunks(32).position(|entry| entry[0] == 0xc1 && entry[2..].starts_with(&name)).unwrap();
        START * SECTOR + (at as u64 - 2) * 32
    }

    /// The checker needs the section by itself.
    fn section(&self) -> PathBuf {
        let part = self.path.with_extension("part");
        let mut from = vec![0; (SECTORS * SECTOR) as usize];
        self.card.read_exact_at(&mut from, START * SECTOR).unwrap();
        fs::write(&part, from).unwrap();
        part
    }

    fn check(&self, how: &str) -> i32 {
        let part = self.section();
        let done = Command::new("fsck.exfat").arg(how).arg(&part).output().unwrap();
        self.card.write_all_at(&fs::read(&part).unwrap(), START * SECTOR).unwrap();
        done.status.code().unwrap()
    }

    fn repair(&mut self) {
        assert_eq!(self.state(), State::Dirty);
        let code = self.check("-p");
        assert!(code <= 1, "fsck.exfat says {code}");
        mark_clean(&mut self.card, SIGNATURE).unwrap();
        assert_eq!(self.state(), State::Clean);
        assert_eq!(self.check("-n"), 0);
        assert_eq!(self.read(KEPT), Some(game(2)));
    }

    fn read(&mut self, path: &[&str]) -> Option<Vec<u8>> {
        let own = ExFat::read(&mut self.card, START).unwrap().unwrap();
        let mut bytes = Vec::new();
        for place in own.place(&mut self.card, path).unwrap()? {
            let mut part = vec![0; (place.end - place.start) as usize];
            self.card.read_exact_at(&mut part, place.start).unwrap();
            bytes.extend(part);
        }
        Some(bytes)
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(self.path.with_extension("part"));
    }
}

#[test]
fn only_marked() {
    let mut test = Test::new("marked");
    assert_eq!(test.state(), State::Clean);
    let before = fs::read(&test.path).unwrap();
    test.mark();
    test.repair();
    assert_eq!(test.read(HURT), Some(game(1)));
    assert!(fs::read(&test.path).unwrap() == before);
    assert!(log::places(&mut test.card, SIGNATURE).unwrap().is_some());
}

/// What a copy leaves when it is cut short: space taken by nothing, a file without space, entries half written.
#[test]
fn files_cut_short() {
    let heap = |test: &Test| START * SECTOR + test.number(88) * SECTOR;
    let mut test = Test::new("lost");
    test.change(heap(&test) + 700, |_| 0xff);
    test.mark();
    test.repair();
    assert_eq!(test.read(HURT), Some(game(1)));

    let mut test = Test::new("free");
    // The first files' clusters, in the map of what is taken.
    test.change(heap(&test) + 1, |_| 0);
    test.mark();
    test.repair();

    let mut test = Test::new("half");
    test.change(test.entries("hurt.bin") + 32 + 24, |length| length ^ 0x55);
    test.mark();
    test.repair();

    let mut test = Test::new("chain");
    let first = test.card.read_first(test.entries("hurt.bin") + 32 + 20);
    let table = START * SECTOR + test.number(80) * SECTOR;
    test.card.write_all_at(&[0; 4], table + first * 4 + 4).unwrap();
    test.mark();
    test.repair();
}

trait First {
    fn read_first(&self, at: u64) -> u64;
}

impl First for File {
    fn read_first(&self, at: u64) -> u64 {
        let mut number = [0; 4];
        self.read_exact_at(&mut number, at).unwrap();
        u32::from_le_bytes(number).into()
    }
}

/// The power goes while the Pi repairs. The checker takes the mark away last, so the next start does it again.
#[test]
fn a_repair_that_is_cut_short_is_done_again() {
    let mut test = Test::new("cut");
    let heap = START * SECTOR + test.number(88) * SECTOR;
    test.change(heap + 700, |_| 0xff);
    test.change(test.entries("hurt.bin") + 32 + 24, |length| length ^ 0x55);
    test.mark();
    let hurt = fs::read(&test.path).unwrap();
    let mut cut = 0;
    for wait in 0..60 {
        test.card.write_all_at(&hurt, 0).unwrap();
        let part = test.section();
        let mut check = Command::new("fsck.exfat").arg("-p").arg(&part).stdout(Stdio::null()).spawn().unwrap();
        thread::sleep(Duration::from_micros(wait * 25));
        let _ = check.kill();
        cut += usize::from(check.wait().unwrap().code().is_none());
        test.card.write_all_at(&fs::read(&part).unwrap(), START * SECTOR).unwrap();
        if test.state() == State::Dirty {
            test.repair();
        }
        assert_eq!(test.check("-n"), 0);
        assert_eq!(test.read(KEPT), Some(game(2)));
    }
    println!("{cut} of 60 were cut short");
    assert!(cut > 5);
}

#[test]
fn a_wiped_one_is_not_booty_games() {
    let test = Test::new("wiped");
    let mut card = test.card.try_clone().unwrap();
    card.write(START, &[0; SECTOR as usize]).unwrap();
    assert_eq!(grow(&mut card, SIGNATURE).unwrap().state, State::Other);
    assert!(log::places(&mut card, SIGNATURE).unwrap().is_none());
}
