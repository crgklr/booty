//! The catalog that ships (`catalog/booty.db`) against the working one it is made from.

use booty_library::*;
use rusqlite::Connection;
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

/// Ultimate Marvel vs. Capcom 2, whose art is Booty's own.
const ULTIMATE: i64 = 261;
const REGION: booty_proto::Region = booty_proto::Region::Japan;

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/booty.db")
}

/// A test file is a title, a serial and a system's letter, a line each.
struct Lines;

impl ReadInside for Lines {
    fn read(&self, path: &Path) -> Result<Inside, ReadProblem> {
        let text = fs::read_to_string(path)?;
        let mut lines = text.lines().map(str::to_owned);
        let titles = lines.next().filter(|line| !line.is_empty()).into_iter().collect();
        Ok(Inside { titles, serial: lines.next().filter(|line| !line.is_empty()), ..Inside::default() })
    }
}

#[test]
fn it_opens_and_every_game_has_art_with_a_source() {
    let data = tempfile::tempdir().unwrap();
    let place = data.path().to_path_buf();
    let library =
        Library::open(Places { catalog: shipped(), media: place.clone(), games: place.clone(), data: place }).unwrap();
    let art = library.art().unwrap();
    assert_eq!(art.len(), 174);
    assert!(art.values().all(|art| !art.is_empty()));
    let own = |art: &Art| matches!(art.from, ArtFrom::Booty { .. });
    assert!(art.iter().all(|(id, art)| art.iter().all(|a| own(a) == (*id == ULTIMATE))));
    assert!(list_number(&shipped()).is_some_and(|number| number > 0));
    let all: Vec<&Art> = art.values().flatten().collect();
    assert!(all.iter().all(|a| a.bytes > 0 && a.sha1.len() == 40 && a.width > 0 && a.height > 0));
    assert!(all.iter().filter_map(|a| a.clip.as_ref()).all(|clip| clip.poster.is_some() && clip.start < clip.end));
}

/// The home-made Ultimate and the game it is made from are told apart by what is written inside, whatever the files are called.
#[test]
fn ultimate_and_the_original_are_two_games() {
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().to_path_buf();
    fs::write(place.join("a.bin"), "ULTIMATE MVSC2\nBUM2").unwrap();
    fs::write(place.join("c.bin"), "ULTIMATE MARVEL VS. CAPCOM 2\nBUM2").unwrap();
    fs::write(place.join("b.bin"), "MARVEL VS CAPCOM2  JAPAN\nBBG0").unwrap();
    let library =
        Library::open(Places { catalog: shipped(), media: place.clone(), games: place.clone(), data: place }).unwrap();
    library.scan(&Lines, |_| {}).unwrap();
    let games: BTreeSet<_> = library.games(&Filter::default()).iter().map(|g| format!("{:?}", g.key)).collect();
    let both = [ULTIMATE, 146].map(|id| format!("{:?}", GameKey::Catalog(id)));
    assert_eq!(games, both.into());
}

/// Every clue in the working catalog, as a file, gives the same shelf and the same pages with both.
#[test]
fn it_answers_exactly_as_the_working_catalog_does() {
    let Some(working) = env::var_os("BOOTY_CATALOG").map(PathBuf::from).filter(|p| p.exists()) else {
        println!("SKIPPED: BOOTY_CATALOG is not set");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    fs::create_dir(&games).unwrap();
    let db = Connection::open_with_flags(&working, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let clues = |sql: &str| -> BTreeSet<String> {
        db.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    for name in clues("SELECT filename FROM known_files WHERE filename NOT LIKE '%/%'") {
        fs::write(games.join(name), "\n\nx").unwrap();
    }
    for (n, title) in clues("SELECT inside FROM inside_titles").iter().enumerate() {
        fs::write(games.join(format!("title {n}.bin")), format!("{title}\n\n")).unwrap();
    }
    for (n, serial) in clues("SELECT serial FROM serials").iter().enumerate() {
        fs::write(games.join(format!("serial {n}.bin")), format!("\n{serial}\n")).unwrap();
    }
    let media = env::var_os("BOOTY_MEDIA").map(PathBuf::from).unwrap_or_default();
    let everything = |catalog: PathBuf, data: &str| {
        let places = Places { catalog, media: media.clone(), games: games.clone(), data: dir.path().join(data) };
        let library = Library::open(places).unwrap();
        let mut said = vec![format!("{:?}", library.scan(&Lines, |_| {}).unwrap())];
        let games = library.games(&Filter::default());
        let known = games.iter().filter(|g| matches!(g.key, GameKey::Catalog(_))).count();
        for game in &games {
            said.push(format!("{:?}", library.page(&game.key, REGION).unwrap()));
        }
        let mut art: Vec<_> = library.art().unwrap().into_iter().collect();
        art.sort_by_key(|(id, _)| *id);
        said.push(format!("{:?} {:?} {:?}", library.systems(), library.genres(None), library.credits()));
        said.extend([format!("{:?}", library.splash(1000)), format!("{art:?}")]);
        (known, said)
    };
    let (count, ours) = everything(working.clone(), "ours");
    let (_, ships) = everything(shipped(), "ships");
    println!("{count} known games on the shelf, {} answers", ours.len());
    assert!(count > 150);
    for (ours, ships) in ours.iter().zip(&ships) {
        assert!(ours == ships, "{:.600}\n\n{:.600}", ours, ships);
    }
    assert_eq!(ours.len(), ships.len());
}
