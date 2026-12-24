//! Craig's own files, from the catalog to the cabinet's memory. What must arrive was built by the original Python
//! tools: see `parity/rom/images`. Skipped where the catalog or the files are not present.

use super::*;
use booty_library::{Filter, GameKey, Library, Places, RomReader};
use booty_netdimm::{NetDimm, Settings, Tcp};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::{env, io::Read, sync::Mutex};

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

const CVS: &str = "Capcom vs. SNK: Millennium Fight 2000";
const PRO: &str = "Capcom vs. SNK: Millennium Fight 2000 Pro";
const CVS2: &str = "Capcom vs. SNK 2: Mark of the Millennium 2001";
const JUSTICE: &str = "Project Justice";
const MVC2: &str = "Marvel vs. Capcom 2";

/// What Booty does on top of the original tools, and what is there in the file: free play and the unlock in the code
/// itself, and a region of the game's own.
fn ours(title: &str) -> &'static [(u64, &'static [u8])] {
    const REGION: &[u8] = &[0x11, 0xD0, 0x0B, 0, 9, 0, 9, 0, 9, 0];
    const FIRST: &[u8] = &[0xC3, 0x66];
    const SECOND: &[u8] = &[0xB3, 0x66];
    match title {
        MVC2 => &[
            (0xAA30, &[0xFF, 0xFA, 0xFC, 0xC0, 0x00, 0x33, 0x80, 0x01]),
            (0x1D8138, &[0x42, 0x84]),
            (0x1D8390, REGION),
            (0x1D8764, FIRST),
            (0x1D88F4, SECOND),
            (0x3CC020, REGION),
            (0x3CC3F4, FIRST),
            (0x3CC584, SECOND),
        ],
        CVS2 => &[
            (0x221A, &[0xDC, 0x02]),
            (0x116450, REGION),
            (0x116824, FIRST),
            (0x1169B4, SECOND),
            (0x20BAD0, REGION),
            (0x20BEA4, FIRST),
            (0x20C034, SECOND),
        ],
        CVS => &[(0x240E, &[0xDC, 0x03])],
        PRO => &[(0xFEF18, &[0x42, 0x84])],
        _ => &[],
    }
}

/// An image without what is [`ours`]. The rest must be what the original tools build, to the byte.
struct Without<R> {
    image: R,
    at: u64,
    ours: &'static [(u64, &'static [u8])],
}

impl<R> Without<R> {
    fn new(title: &str, image: R) -> Self {
        Without { image, at: 0, ours: ours(title) }
    }
}

impl<R: Read> Read for Without<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let got = self.image.read(out)?;
        for (start, bytes) in self.ours {
            for (at, byte) in (*start..).zip(*bytes) {
                if let Some(there) = at.checked_sub(self.at).filter(|there| *there < got as u64) {
                    out[there as usize] = *byte;
                }
            }
        }
        self.at += got as u64;
        Ok(got)
    }
}

/// The original tools let every game run as the cabinet's region, so that is what to choose to compare with them.
fn as_cabinet(title: &str, options: &Options, region: Region) -> Options {
    let mut options = options.clone();
    if title == MVC2 || title == CVS2 {
        let name = if region == Region::Usa { "USA".to_owned() } else { format!("{region:?}") };
        options.settings.entry("Region".into()).or_insert(name);
    }
    options
}

fn sha1(mut image: impl Read) -> String {
    let mut hash = Sha1::new();
    let mut piece = vec![0; 1 << 20];
    loop {
        match image.read(&mut piece).unwrap() {
            0 => return hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect(),
            got => hash.update(&piece[..got]),
        }
    }
}

/// Reads Marvel vs. Capcom 2 back out of the cabinet's memory.
fn held(setup: &Setup) -> (u64, String) {
    let mut out = Vec::new();
    let mut dimm = NetDimm::on(Tcp::new(setup.cabinet.address().port()), "127.0.0.1", Settings::default());
    let size = dimm.receive(&mut out, &mut |_, _| ()).unwrap().unwrap();
    (size, sha1(Without::new(MVC2, out.as_slice())))
}

#[test]
fn marvel_vs_capcom_2_arrives_unlocked_even_after_a_broken_connection_and_at_power_on() {
    let Some((_folder, library)) = library() else { return };
    let mut game = request(&library, 146);
    // Any cabinet in the catalog's own terms will do; this one is a NAOMI.
    assert_eq!(game.system, System::Naomi);
    assert!(game.options.unlock && game.options.free_play, "without anyone asking");
    // The original tools built none with free play alone.
    game.options = as_cabinet(MVC2, &Options { free_play: false, ..game.options }, Region::Japan);
    let expected = by_source();
    let expected = |options: &Options| {
        let same =
            |row: &&BySource| row.region == Region::Japan && as_cabinet(MVC2, &row.options, row.region) == *options;
        expected.iter().filter(|row| row.game == 146).find(same).unwrap()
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
    assert_eq!(own.clone().count(), 3, "one of them with a value there is no more");
    assert!(own.all(|row| {
        let options = as_cabinet(MVC2, &row.options, row.region);
        library.set_options(&key, &options).unwrap();
        let game = request(&library, 146);
        let mut image = GameFiles.prepare(&game, &known_cabinet(), &Arc::default()).unwrap();
        let mut image = Without::new(MVC2, image.open().unwrap());
        game.options == options && booty_netdimm::crc(&mut image).unwrap() == row.crc
    }));
}

#[test]
fn every_choice_for_every_game_gives_what_the_original_tools_build() {
    let Some((_folder, library)) = library() else { return };
    let rows = by_source();
    assert_eq!(library.games(&Filter::default()).len(), 15);
    for game in library.games(&Filter::default()) {
        let GameKey::Catalog(id) = game.key else { panic!("{} is not known", game.title) };
        // The original tools have no unlock for Project Justice.
        let unlocks = game.title == JUSTICE || rows.iter().any(|row| row.game == id && row.options.unlock);
        assert_eq!(library.options(&game.key).unwrap().unlock, unlocks, "{}", game.title);
    }
    let next = Mutex::new(rows.iter());
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let Some(row) = next.lock().unwrap().next() else { return };
                    let game = Game {
                        options: as_cabinet(&row.title, &row.options, row.region),
                        ..request(&library, row.game)
                    };
                    let cabinet = proto::Cabinet { region: row.region, ..known_cabinet() };
                    let mut image = GameFiles.prepare(&game, &cabinet, &Arc::default()).unwrap();
                    assert_eq!(image.size(), row.size, "{} {:?}", row.title, row.options);
                    let sum = sha1(Without::new(&row.title, image.open().unwrap()));
                    assert_eq!(sum, row.sha1, "{} {:?}", row.title, row.options);
                    let crc = booty_netdimm::crc(&mut Without::new(&row.title, image.open().unwrap())).unwrap();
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
        let names: Vec<_> = takes.settings.iter().map(|setting| setting.name.as_str()).collect();
        assert_eq!(names.first() == Some(&"Region"), [MVC2, CVS2].contains(&game.title.as_str()), "{}", game.title);
        assert_eq!(names.len() > 1, id == 146, "only Marvel vs. Capcom 2 has a definition");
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
