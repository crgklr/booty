//! The log goes into its own bytes on BOOTY GAMES, and nothing else on the card ever changes.

use booty_card::{
    SECTOR,
    exfat::{self, Content, Node},
    log,
};
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const START: u64 = 8192;
const SECTORS: u64 = 1 << 20;

fn card(name: &str, nodes: &[Node]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("booty-log-{name}-{}", std::process::id()));
    let mut table = [0; SECTOR as usize];
    table[440..444].copy_from_slice(&0xb007_1e5d_u32.to_le_bytes());
    table[466] = 7;
    table[470..474].copy_from_slice(&(START as u32).to_le_bytes());
    table[474..478].copy_from_slice(&(SECTORS as u32).to_le_bytes());
    table[510..].copy_from_slice(&[0x55, 0xaa]);
    let card = File::create(&path).unwrap();
    card.write_all_at(&table, 0).unwrap();
    card.write_all_at(&exfat::make(START, SECTORS, nodes).unwrap(), START * SECTOR).unwrap();
    card.set_len((START + SECTORS) * SECTOR).unwrap();
    path
}

fn write(card: &Path, text: &[u8]) -> bool {
    let mut program = Command::new(env!("CARGO_BIN_EXE_booty-card"));
    let mut running = program.arg("log").arg(card).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    // It stops reading when it has enough.
    let _ = running.stdin.take().unwrap().write_all(text);
    running.wait().unwrap().success()
}

fn game() -> Node {
    Node::new("game.bin", Content::File(vec![7; 9 << 20]), 0).unwrap()
}

#[test]
fn only_the_logs_own_bytes_change() {
    let path = card("own", &[game(), log::folder(0), Node::new("after.bin", Content::File(vec![9; 999]), 0).unwrap()]);
    let before = fs::read(&path).unwrap();
    let title = log::page(b"", SECTOR);
    let at = before.chunks(SECTOR as usize).position(|sector| *sector == title[..]).unwrap() * SECTOR as usize;
    assert_eq!(at % (4 << 20), 0);
    let end = at + log::SIZE as usize;
    let long = vec![b'x'; 20 << 20];
    for text in [&b"first\n"[..], &long, b"last\n", b""] {
        assert!(write(&path, text));
        let after = fs::read(&path).unwrap();
        assert!(after[..at + SECTOR as usize] == before[..at + SECTOR as usize] && after[end..] == before[end..]);
        assert!(after[at..end] == log::page(&text[..text.len().min((log::SIZE - SECTOR) as usize)], log::SIZE));
    }
    assert!(fs::read(&path).unwrap() == before);
    fs::remove_file(path).unwrap();
}

#[test]
fn nothing_is_written_when_in_doubt() {
    let other = Node::new("Booty log.txt", Content::File(vec![b'm'; 1 << 20]), 0).unwrap();
    let theirs = Node::new("Logs", Content::Folder(vec![other]), 0).unwrap();
    let marked = card("marked", &[log::folder(0)]);
    File::options().write(true).open(&marked).unwrap().write_all_at(&[2], START * SECTOR + 106).unwrap();
    for path in [card("none", &[game()]), card("theirs", &[theirs]), marked] {
        let before = fs::read(&path).unwrap();
        assert!(write(&path, b"text"));
        assert!(fs::read(&path).unwrap() == before);
        fs::remove_file(path).unwrap();
    }
}
