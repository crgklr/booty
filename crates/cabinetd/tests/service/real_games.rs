//! Craig's own files, from the catalog to the cabinet's memory. What must arrive was built by the original Python
//! tools: see `parity/rom/images`. Skipped where the catalog or the files are not present.

use super::*;
use booty_library::{Filter, GameKey, Library, Places, RomReader};
use booty_netdimm::{NetDimm, Settings, Tcp};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::{env, sync::Mutex};

/// One image as the original tools made it.
#[derive(Deserialize)]
struct BySource {
    game: i64,
    title: String,
    region: Region,
    options: Options,
    size: u64,
    crc: u32,
    sha1: String,
}

fn by_source() -> Vec<BySource> {
    serde_json::from_str(include_str!("images_by_source.json")).unwrap()
}

/// The library over Craig's files, under names that say nothing. `None` where they are not present.
fn library() -> Option<(tempfile::TempDir, Library)> {
    let place = |name| env::var_os(name).map(PathBuf::from).filter(|path| path.exists());
    let (Some(catalog), Some(files)) = (place("BOOTY_CATALOG"), place("BOOTY_TEST_ROMS")) else {
        println!("SKIPPED: BOOTY_CATALOG and BOOTY_TEST_ROMS are not both set");
        return None;
    };
    let folder = tempfile::tempdir().unwrap();
    let games = folder.path().join("games");
    fs::create_dir(&games).unwrap();
    for (number, file) in fs::read_dir(files).unwrap().enumerate() {
        std::os::unix::fs::symlink(file.unwrap().path(), games.join(format!("{number}.bin"))).unwrap();
    }
    let data = folder.path().join("data");
    let library = Library::open(Places { catalog, media: PathBuf::new(), games, data }).unwrap();
    library.scan(&RomReader, |_| ()).unwrap();
    Some((folder, library))
}

/// The message the door sends for this game, with the options the library gives.
fn request(library: &Library, id: i64) -> Game {
    let page = library.page(&GameKey::Catalog(id), Region::Japan).unwrap().expect("not in the folder");
    let system = page.game.system.unwrap();
    Game { id: Some(id), title: page.game.title, system, file: page.files[0].path.clone(), options: page.options }
}

struct Hashed(Sha1);

impl Write for Hashed {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn hex(hash: Sha1) -> String {
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads the game back out of the cabinet's memory.
fn held(setup: &Setup) -> (u64, String) {
    let mut out = Hashed(Sha1::new());
    let mut dimm = NetDimm::on(Tcp::new(setup.cabinet.address().port()), "127.0.0.1", Settings::default());
    let size = dimm.receive(&mut out, &mut |_, _| ()).unwrap().unwrap();
    (size, hex(out.0))
}

#[test]
fn marvel_vs_capcom_2_arrives_unlocked_even_after_a_broken_connection_and_at_power_on() {
    let Some((_folder, library)) = library() else { return };
    let mut game = request(&library, 146);
    // Any cabinet in the catalog's own terms will do; this one is a NAOMI.
    assert_eq!((game.system, game.options.unlock), (System::Naomi, true), "unlocked without anyone asking");
    let expected = by_source();
    let expected = |options: &Options| {
        expected.iter().find(|row| row.game == 146 && row.region == Region::Japan && row.options == *options).unwrap()
    };

    let behavior = Behavior { keep_data: true, break_after: 70_000_000, breaks: 1, ..Default::default() };
    let mut setup = Setup::new(behavior);
    setup.prepare = Arc::new(GameFiles);
    setup.start();
    let mut door = setup.door();
    door.until(|now| *now == Now::Empty);
    door.send(&game);
    door.until(is_loaded);
    assert_eq!(count(&setup, RESTART_FOR_SEND), 2, "the connection broke and the game was sent again");
    let row = expected(&game.options);
    assert_eq!(held(&setup), (row.size, row.sha1.clone()));

    // Everything at once, as the game that loads when the cabinet comes on.
    (game.options.free_play, game.options.mute_attract) = (true, true);
    let row = expected(&game.options);
    door.ask(Request::SetPowerOn { power_on: PowerOn::Game { game: game.clone() } });
    setup.cabinet.power(false);
    door.until(|now| matches!(now, Now::Unreachable { .. }));
    setup.cabinet.power(true);
    let seen = door.until(is_loaded);
    assert_eq!(seen.last(), Some(&Now::Loaded { game, may_be_in_use: true }));
    assert_eq!(held(&setup), (row.size, row.sha1.clone()));
}

#[test]
fn settings_the_owner_saved_reach_the_image() {
    let Some((_folder, library)) = library() else { return };
    let key = GameKey::Catalog(146);
    let rows = by_source();
    let mut own = rows.iter().filter(|row| row.game == 146 && row.options.settings.contains_key("Difficulty"));
    assert_eq!(own.clone().count(), 2, "one with new values, one with a value there is no more");
    assert!(own.all(|row| {
        library.set_options(&key, &row.options).unwrap();
        let game = request(&library, 146);
        let mut image = GameFiles.prepare(&game, &known_cabinet(), &Arc::default()).unwrap();
        game.options == row.options && booty_netdimm::crc(&mut image.open().unwrap()).unwrap() == row.crc
    }));
}

#[test]
fn every_choice_for_every_game_gives_what_the_original_tools_build() {
    let Some((_folder, library)) = library() else { return };
    let rows = by_source();
    assert_eq!(library.games(&Filter::default()).len(), 15);
    for game in library.games(&Filter::default()) {
        let GameKey::Catalog(id) = game.key else { panic!("{} is not known", game.title) };
        let unlocks = rows.iter().any(|row| row.game == id && row.options.unlock);
        assert_eq!(library.options(&game.key).unwrap().unlock, unlocks, "{}", game.title);
    }
    let next = Mutex::new(rows.iter());
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let Some(row) = next.lock().unwrap().next() else { return };
                    let game = Game { options: row.options.clone(), ..request(&library, row.game) };
                    let cabinet = proto::Cabinet { region: row.region, ..known_cabinet() };
                    let mut image = GameFiles.prepare(&game, &cabinet, &Arc::default()).unwrap();
                    assert_eq!(image.size(), row.size, "{} {:?}", row.title, row.options);
                    let mut out = Hashed(Sha1::new());
                    io::copy(&mut image.open().unwrap(), &mut out).unwrap();
                    assert_eq!(hex(out.0), row.sha1, "{} {:?}", row.title, row.options);
                    let crc = booty_netdimm::crc(&mut image.open().unwrap()).unwrap();
                    assert_eq!(crc, row.crc, "{} {:?}", row.title, row.options);
                }
            });
        }
    });
}

#[test]
fn the_library_offers_exactly_what_the_service_accepts() {
    let Some((_folder, library)) = library() else { return };
    for game in library.games(&Filter::default()) {
        let takes = library.page(&game.key, Region::Japan).unwrap().unwrap().takes;
        let GameKey::Catalog(id) = game.key else { panic!("{} is not known", game.title) };
        println!("{}: {takes:?}", game.title);
        assert_eq!(!takes.settings.is_empty(), id == 146, "only Marvel vs. Capcom 2 has a definition");
        for wish in 0..8 {
            let (unlock, free_play, mute_attract) = (wish & 1 != 0, wish & 2 != 0, wish & 4 != 0);
            let offered =
                (takes.unlock || !unlock) && (takes.free_play || !free_play) && (takes.mute_attract || !mute_attract);
            let options = Options { unlock, free_play, mute_attract, ..Options::default() };
            let answer =
                GameFiles.prepare(&Game { options, ..request(&library, id) }, &known_cabinet(), &Arc::default());
            assert_eq!(answer.is_ok(), offered, "{} {wish}", game.title);
            let refusal = matches!(answer.err(), None | Some(Problem::UnlockFailed | Problem::OptionFailed { .. }));
            assert!(refusal, "{} {wish}", game.title);
        }
    }
}
