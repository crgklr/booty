use super::*;
use crate::Sector;
use std::{collections::BTreeMap, fs::File, process::Command};

/// What `make` made, as part of a card.
struct Made {
    start: u64,
    bytes: Vec<u8>,
}

impl Card for Made {
    fn sectors(&mut self) -> io::Result<u64> {
        Ok(self.start + self.bytes.len() as u64 / SECTOR)
    }
    fn read(&mut self, at: u64) -> io::Result<Sector> {
        let sectors = self.bytes.as_chunks().0;
        sectors.get((at - self.start) as usize).copied().ok_or(io::ErrorKind::UnexpectedEof.into())
    }
    fn write(&mut self, at: u64, data: &Sector) -> io::Result<()> {
        put(&mut self.bytes, ((at - self.start) * SECTOR) as usize, data);
        Ok(())
    }
}

const START: u64 = 1284 * 2048;
const TIME: u32 = 46 << 25 | 12 << 21 | 23 << 16;

fn file(name: &str, content: &[u8]) -> Node {
    Node::new(name, Content::File(content.to_vec()), TIME).unwrap()
}

fn folder(name: &str, nodes: Vec<Node>) -> Node {
    Node::new(name, Content::Folder(nodes), TIME).unwrap()
}

fn some_nodes() -> Vec<Node> {
    let long = "A game with a very long name, as some of them have - Übung für Pokémon ñ (USA, Rev A) [ÿ].bin";
    let game: Vec<u8> = (0..5_000_000u32).map(|n| (n / 7) as u8).collect();
    vec![
        folder("Art", vec![]),
        folder("Games", vec![file(long, &game), folder("Inside", vec![file("deep.bin", b"deep")])]),
        file(".hidden", b""),
        file("READ ME.txt", b"hello"),
    ]
}

const GB: u64 = 1_000_000_000;

#[test]
fn it_is_sound_at_any_size_and_holds_what_was_put_there() {
    let path = std::env::temp_dir().join(format!("booty-exfat-{}", std::process::id()));
    let expected =
        BTreeMap::from([(14, 128), (64, 128), (128, 128), (256, 256), (512, 512), (1000, 1024), (2199, 2048)]);
    for (size, cluster_kib) in expected {
        let sectors = (size * GB / SECTOR - START) / BLOCK * BLOCK;
        let bytes = make(START, sectors, &some_nodes()).unwrap();
        let mut made = Made { start: START, bytes };
        let own = ExFat::read(&mut made, START).unwrap().unwrap();
        assert_eq!((own.per_cluster / 2, own.dirty), (cluster_kib, false), "{size} GB");
        assert_eq!((START + own.heap) % BLOCK, 0);
        let read = own.nodes(&mut made).unwrap();
        assert!(make(START, sectors, &read).unwrap() == made.bytes, "{size} GB");

        std::fs::write(&path, &made.bytes).unwrap();
        File::options().write(true).open(&path).unwrap().set_len(sectors * SECTOR).unwrap();
        let checked = Command::new("fsck.exfat").arg("-n").arg(&path).output().expect("fsck.exfat");
        let said = String::from_utf8_lossy(&checked.stdout);
        assert!(checked.status.success() && said.contains("clean"), "{size} GB: {said}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_file_is_found_where_it_is() {
    let mut made = Made { start: START, bytes: make(START, 20_000_000, &some_nodes()).unwrap() };
    let own = ExFat::read(&mut made, START).unwrap().unwrap();
    let Content::Folder(games) = &some_nodes()[1].content else { panic!() };
    let Content::File(game) = &games[0].content else { panic!() };
    let name = "A game with a very long name, as some of them have - Übung für Pokémon ñ (USA, Rev A) [ÿ].bin";
    let places = own.place(&mut made, &["Games", name]).unwrap().unwrap();
    let bytes = places.into_iter().flat_map(|place| {
        let from = |at: u64| (at - START * SECTOR) as usize;
        made.bytes[from(place.start)..from(place.end)].to_vec()
    });
    assert!(bytes.eq(game.iter().copied()));
    for missing in [&["Games"][..], &["games", "x"], &["READ ME.txt", "x"], &[]] {
        assert_eq!(own.place(&mut made, missing).unwrap(), None);
    }
}

#[test]
fn damage_is_an_error_and_never_a_loop() {
    let nodes = [folder("Games", vec![folder("Inside", vec![file("deep.bin", b"deep")])])];
    let mut made = Made { start: START, bytes: make(START, 20_000_000, &nodes).unwrap() };
    let own = ExFat::read(&mut made, START).unwrap().unwrap();
    let root = ((own.sector(own.root) - START) * SECTOR) as usize;
    let table = (TABLE_AT * SECTOR) as usize;
    let mut read = 0;
    for at in (64..120).chain(table..table + 40).chain((root..root + 7 * ENTRY).step_by(3)) {
        let good = made.bytes[at];
        for value in [0, 1, 6, 0xff] {
            made.bytes[at] = value;
            if let Ok(Some(own)) = ExFat::read(&mut made, START) {
                read += usize::from(own.nodes(&mut made).is_ok());
            }
        }
        made.bytes[at] = good;
    }
    assert!(read > 0);
}

#[test]
fn too_small_for_what_is_on_it() {
    assert!(make(START, 20_000, &some_nodes()).is_none());
    assert!(make(START, 100, &[]).is_none());
}

#[test]
fn letters_have_the_capitals_every_system_gives_them() {
    let capitals = |text: &str| text.encode_utf16().map(capital).collect::<Vec<_>>();
    assert_eq!(capitals("booty Pokémon ÿ 1é"), "BOOTY POKÉMON Ÿ 1É".encode_utf16().collect::<Vec<_>>());
}
