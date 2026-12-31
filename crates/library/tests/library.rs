//! The library from the outside, on a small made-up catalog and Games folder.

use booty_library::*;
use rusqlite::Connection;
use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tempfile::TempDir;

/// Test files are one title per line. `DAMAGED` is a damaged file, `CARD ERROR` a card that fails.
#[derive(Default)]
struct Lines {
    reads: AtomicUsize,
}

impl ReadInside for Lines {
    fn read(&self, path: &Path) -> Result<Inside, ReadProblem> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let text = fs::read_to_string(path)?;
        if text.starts_with("DAMAGED") {
            return Err(Damage::CutShort.into());
        }
        if text.starts_with("CARD ERROR") {
            return Err(std::io::Error::other("card").into());
        }
        let system = text.contains("NAOMI2").then_some(System::Naomi2);
        let serial = text.lines().find_map(|line| line.strip_prefix("SERIAL ")).map(str::to_string);
        let can = |what| text.contains(what);
        let takes = FileTakes {
            unlock: can("UNLOCK"),
            free_play: can("FREE PLAY"),
            mute_attract: can("MUTE"),
            settings: can("SETTINGS"),
        };
        Ok(Inside { titles: text.lines().map(str::to_string).collect(), serial, system, takes })
    }
}

const JAPAN: booty_proto::Region = booty_proto::Region::Japan;

const TWO: &str = "SHARED TITLE\npadding that makes this the known file\nUNLOCK FREE PLAY MUTE SETTINGS";

/// Games: 1 Alpha, 2 Shared Title, 3 Shared Title Pro (known by fingerprint), 4 The Beta (NAOMI 2), 5 1945.
fn catalog(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(include_str!("../catalog.sql")).unwrap();
    let sha1: String = {
        use sha1::{Digest, Sha1};
        Sha1::digest(TWO).iter().map(|b| format!("{b:02x}")).collect()
    };
    db.execute_batch(&format!(
        "INSERT INTO systems VALUES(1,'naomi','NAOMI',1,'About NAOMI','#F26B3A','#141014','#141014','#FFFFFF'),
                                   (2,'naomi2','NAOMI 2',2,NULL,'#4A2FC4','#FFFFFF','#FFD500','#141014'),
                                   (3,'triforce','Triforce',3,NULL,'#1C66B8','#FFFFFF','#F2C230','#141014');
         INSERT INTO system_crops SELECT id,'foot',0,0,0.5,1 FROM systems UNION ALL SELECT id,'square',0,0,1,1 FROM systems;
         INSERT INTO games(id,title,sort_title,system_id,year,genre,main_title,rest_of_title,field,text,accent,accent_text,screen,description) VALUES
           (1,'Alpha','alpha',1,1999,'Fighting','Alpha','','#010203','#FFFFFF','#FFFFFF','#000000','vertical','About Alpha'),
           (2,'Shared Title','shared title',1,2001,'Fighting','Shared','Title','#010203','#FFFFFF','#FFFFFF','#000000',NULL,NULL),
           (3,'Shared Title Pro','shared title pro',1,2002,'Puzzle','Shared','Title Pro','#010203','#FFFFFF','#FFFFFF','#000000',NULL,NULL),
           (4,'The Beta','beta',2,NULL,'Puzzle','The Beta','','#010203','#FFFFFF','#FFFFFF','#000000',NULL,NULL),
           (5,'1945','1945',1,2000,NULL,'1945','','#010203','#FFFFFF','#FFFFFF','#000000',NULL,NULL);
         INSERT INTO inside_titles VALUES('alpha',1,'name',0,'name',NULL),('sharedtitle',2,'name',0,'name',NULL),('sharedtitle',3,'file',1,'confirmed',NULL),('beta',4,'name',0,'name',NULL);
         UPDATE games SET controls='steering wheel and pedals', special=1, needs_note='Needs a boat.', memory_mb=256, refused_by='usa', version='Export', variant_of=5 WHERE id=1;
         INSERT INTO game_needs VALUES(1,'wheel'),(1,'card reader');
         INSERT INTO game_runs_on VALUES(1,2),(1,1);
         INSERT INTO inside_titles VALUES('twins',4,'list',0,'two sources',NULL),('twins',5,'list',1,'two sources',NULL);
         INSERT INTO serials VALUES('BET0',4,'one source',NULL);
         INSERT INTO inside_corrections VALUES('placeholder',NULL,'test');
         INSERT INTO fingerprints VALUES('{sha1}',{},3,'pro.bin',NULL,NULL,NULL,NULL,'2026','own file');
         INSERT INTO known_files VALUES('Old1945.bin',5,NULL),('alpha.bin',1,NULL);
         INSERT INTO media(id,game_id,kind,path,source,source_id,width,height,seconds,position,is_primary) VALUES
           (1,1,'cover','media/igdb/cover.jpg','igdb','a',300,400,NULL,0,1),(2,1,'screenshot','media/igdb/second.jpg','igdb','b',640,480,NULL,0,0),
           (3,1,'screenshot','media/igdb/first.jpg','igdb','c',640,480,NULL,1,1),(4,1,'gameplay','media/screenscraper/1.mp4','screenscraper','1',640,480,30.5,0,1),
           (5,1,'logo','media/screenscraper/gone.png','screenscraper','1',9,9,NULL,0,1);
         INSERT INTO page_words VALUES(1,'3 on 3 tag',NULL),(4,NULL,'It floats.');
         INSERT INTO roster_words VALUES(1,1,0,'C'),(1,0,1,'B'),(1,0,0,'A');
         INSERT INTO credits VALUES(1,'Pictures Inc.','https://example.com'),(2,'A Friend',NULL);
         INSERT INTO credit_gives VALUES(1,'video'),(1,'words'),(2,'tools');
         INSERT INTO crops VALUES(1,'foot',1,0.25,0,0.75,1,'rule');
         INSERT INTO clips VALUES(4,1500,29000,'rule','media/posters/one.jpg',640,480);
         INSERT INTO splash VALUES(1,5,1,0,0,1,1,'hand'),(2,1,3,0,0,1,1,'hand'),(3,1,5,0,0,1,1,'rule'),(4,1,1,0,0.25,1,0.75,'rule'),(5,4,1,0,0,1,1,'rule');",
        TWO.len()
    ))
    .unwrap();
}

struct Booty {
    dir: TempDir,
}

impl Booty {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let booty = Self { dir };
        for folder in ["games", "media/igdb", "media/screenscraper", "media/posters", "data"] {
            fs::create_dir_all(booty.at(folder)).unwrap();
        }
        for file in ["igdb/cover.jpg", "igdb/first.jpg", "igdb/second.jpg", "screenscraper/1.mp4", "posters/one.jpg"] {
            fs::write(booty.at("media").join(file), "x").unwrap();
        }
        catalog(&booty.at("booty.db"));
        for (name, text) in files {
            booty.add(name, text);
        }
        booty
    }

    fn at(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn add(&self, name: &str, text: &str) {
        let path = self.at("games").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn open(&self) -> Library {
        Library::open(Places {
            catalog: self.at("booty.db"),
            media: self.at("media"),
            games: self.at("games"),
            data: self.at("data"),
        })
        .unwrap()
    }

    fn scanned(&self) -> (Library, ScanReport) {
        let library = self.open();
        let report = library.scan(&Lines::default(), |_| {}).unwrap();
        (library, report)
    }
}

fn titles(games: &[Game]) -> Vec<&str> {
    games.iter().map(|g| g.title.as_str()).collect()
}

const ALPHA: GameKey = GameKey::Catalog(1);

#[test]
fn only_installed_games_are_ever_returned() {
    let booty = Booty::new(&[
        ("a.bin", "ALPHA JAPAN"),
        ("sub/b.BIN", "BETA"),
        ("Old1945.bin", ""),
        ("notes.txt", "hello"),
        ("._a.bin", "junk"),
    ]);
    let (library, report) = booty.scanned();
    assert_eq!(titles(&library.games(&Filter::default())), ["1945", "Alpha", "The Beta"]);
    let systems = library.systems();
    assert_eq!(
        systems.iter().map(|s| (s.system, s.games)).collect::<Vec<_>>(),
        [(System::Naomi, 2), (System::Naomi2, 1)]
    );
    assert_eq!((systems[0].years, systems[1].years), (Some((1999, 2000)), None));
    assert_eq!((systems[0].slug.as_str(), systems[1].slug.as_str()), ("naomi", "naomi2"));
    assert_eq!(titles(&library.games(&Filter { system: Some(System::Naomi2), ..Default::default() })), ["The Beta"]);
    assert_eq!(titles(&library.games(&Filter { genre: Some("Puzzle".into()), ..Default::default() })), ["The Beta"]);
    assert_eq!(titles(&library.games(&Filter { letter: Some('1'), ..Default::default() })), ["1945"]);
    assert_eq!(library.genres(None), [("Fighting".to_string(), 1), ("Puzzle".to_string(), 1)]);
    assert_eq!(library.page(&GameKey::Catalog(2), JAPAN).unwrap(), None);
    assert_eq!((report.files, report.games, report.skipped), (3, 3, vec!["notes.txt".to_string()]));
    assert_eq!(report.damaged, [("Old1945.bin".to_string(), Damage::Empty)]);
}

#[test]
fn a_page_has_everything_and_missing_media_is_none() {
    let booty = Booty::new(&[("a.bin", "ALPHA")]);
    let (library, _) = booty.scanned();
    let page = library.page(&ALPHA, JAPAN).unwrap().unwrap();
    let names: Vec<_> = page.gallery.iter().map(|i| i.path.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["first.jpg", "second.jpg"], "the main one first");
    assert_eq!((page.logo, page.marquee), (None, None));
    assert_eq!(page.description.as_deref(), Some("About Alpha"));
    assert_eq!(page.game.screen, Some(Screen::Vertical));
    assert_eq!(page.game.colors.field, Color::new(1, 2, 3));
    let clip = page.game.clip.unwrap();
    assert_eq!((clip.seconds, clip.start.as_millis(), clip.end.as_millis()), (30.5, 1500, 29000));
    assert_eq!(clip.poster.unwrap().path, booty.at("media/posters/one.jpg"));
    assert!(page.game.still.unwrap().path.ends_with("first.jpg"), "the main screenshot");
    let foot = page.game.foot.unwrap();
    assert_eq!((foot.crop, foot.image.width), (Crop { left: 0.25, top: 0.0, right: 0.75, bottom: 1.0 }, 300));
    assert_eq!(page.game.cover, None);

    fs::remove_dir_all(booty.at("media")).unwrap();
    library.scan(&Lines::default(), |_| {}).unwrap();
    let page = library.page(&ALPHA, JAPAN).unwrap().unwrap();
    assert_eq!((page.game.clip, page.game.foot, page.gallery.len()), (None, None, 0));
}

#[test]
fn a_clip_without_its_poster_still_plays() {
    let booty = Booty::new(&[("a.bin", "ALPHA")]);
    fs::remove_file(booty.at("media/posters/one.jpg")).unwrap();
    let (library, _) = booty.scanned();
    let clip = library.page(&ALPHA, JAPAN).unwrap().unwrap().game.clip.unwrap();
    assert_eq!((clip.poster, clip.start.as_millis()), (None, 1500));
}

#[test]
fn the_splash_shows_installed_games_once_each_picture_in_order() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA")]);
    let library = booty.open();
    assert_eq!(library.splash(9), []);
    library.scan(&Lines::default(), |_| {}).unwrap();
    let names = |most| -> Vec<_> {
        library.splash(most).iter().map(|p| p.image.path.file_name().unwrap().to_owned()).collect()
    };
    // 1945 is not installed, one file is gone, and The Beta shares Alpha's picture.
    assert_eq!(names(9), ["first.jpg", "cover.jpg"]);
    assert_eq!(names(1), ["first.jpg"]);
    assert_eq!(library.splash(9)[1].crop, Crop { left: 0.0, top: 0.25, right: 1.0, bottom: 0.75 });
}

#[test]
fn a_page_has_its_hand_written_words() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA"), ("old1945.bin", "?")]);
    let (library, _) = booty.scanned();
    let words = |id| {
        let page = library.page(&GameKey::Catalog(id), JAPAN).unwrap().unwrap();
        (page.play_style, page.highlight)
    };
    let roster = vec![vec!["A".into(), "B".into()], vec!["C".into()]];
    assert_eq!(words(1), (Some("3 on 3 tag".into()), Some(Highlight::Roster(roster))));
    assert_eq!(words(4), (None, Some(Highlight::Line("It floats.".into()))));
    assert_eq!(words(5), (None, None));
}

#[test]
fn credits_say_who_gave_what() {
    let credits = Booty::new(&[]).open().credits();
    assert_eq!((credits[0].name.as_str(), credits[0].url.as_deref()), ("Pictures Inc.", Some("https://example.com")));
    assert_eq!(credits[0].gave, [Gave::Words, Gave::Video]);
    assert_eq!((credits[1].url.as_deref(), credits[1].gave.as_slice()), (None, &[Gave::Tools][..]));
}

#[test]
fn a_page_says_what_the_game_needs() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA"), ("c.bin", "NOBODY")]);
    let (library, _) = booty.scanned();
    let page = library.page(&ALPHA, JAPAN).unwrap().unwrap();
    assert!(page.game.special);
    assert_eq!((page.version.as_deref(), page.version_of), (Some("Export"), Some(GameKey::Catalog(5))));
    let needs = Needs {
        controls: Some("steering wheel and pedals".into()),
        fit: vec![Need::Wheel, Need::CardReader],
        note: Some("Needs a boat.".into()),
        memory_mb: Some(256),
        runs_on: vec![System::Naomi, System::Naomi2],
        refused_by: Some(Region::Usa),
    };
    assert_eq!(page.needs, needs);
    for key in [GameKey::Catalog(4), GameKey::File("c.bin".into())] {
        let page = library.page(&key, JAPAN).unwrap().unwrap();
        assert!(!page.game.special);
        assert_eq!((page.version, page.needs), (None, Needs::default()));
    }
}

#[test]
fn a_serial_names_a_file_without_a_known_title() {
    let booty = Booty::new(&[("x.bin", "NOBODY\nSERIAL BET0"), ("y.bin", "NOBODY\nSERIAL ABC0")]);
    let (library, report) = booty.scanned();
    let page = library.page(&GameKey::Catalog(4), JAPAN).unwrap().unwrap();
    assert_eq!(page.files[0].matched_by, MatchedBy::Serial);
    assert_eq!(report.unknown, ["y.bin"]);
}

#[test]
fn two_versions_that_look_alike_are_both_playable() {
    let booty = Booty::new(&[("x.bin", "TWINS"), ("y.bin", "TWINS\nlonger")]);
    let (library, report) = booty.scanned();
    assert_eq!(titles(&library.games(&Filter::default())), ["1945", "The Beta"]);
    assert!(report.twice.is_empty());
    // what tells the second one apart is only the first
    let [second] = &report.leaning[..] else { panic!("{:?}", report.leaning) };
    assert_eq!((&second.path, &second.key), (&booty.at("games/y.bin"), &GameKey::Catalog(5)));
    assert_eq!((&second.others[..], &second.filenames[..]), (&[GameKey::Catalog(4)][..], &["old1945.bin".into()][..]));
    // the same file twice is one game
    fs::remove_file(booty.at("games/y.bin")).unwrap();
    booty.add("z.bin", "TWINS");
    let report = library.scan(&Lines::default(), |_| {}).unwrap();
    assert_eq!((library.games(&Filter::default()).len(), report.twice.len()), (1, 1));
}

#[test]
fn a_fingerprint_is_taken_only_when_versions_share_a_title() {
    let booty = Booty::new(&[("x.bin", TWO), ("a.bin", "ALPHA")]);
    let library = booty.open();
    let reader = Lines::default();
    let mut steps = Vec::new();
    let mut before = Vec::new();
    library
        .scan(&reader, |step| {
            if step == ScanStep::Ready {
                before = titles(&library.games(&Filter::default())).iter().map(|t| t.to_string()).collect();
            }
            steps.push(step);
        })
        .unwrap();
    assert_eq!(before, ["Alpha", "Shared Title"], "a best guess is on the shelf while the fingerprint is taken");
    assert_eq!(titles(&library.games(&Filter::default())), ["Alpha", "Shared Title Pro"]);
    assert_eq!(steps[2..], [ScanStep::Ready, ScanStep::Fingerprints { done: 0, of: 1 }]);
    let page = library.page(&GameKey::Catalog(3), JAPAN).unwrap().unwrap();
    assert_eq!((page.files[0].matched_by, page.takes.unlock), (MatchedBy::Fingerprint, true));

    // Next start: nothing is read and nothing is fingerprinted.
    drop(library);
    let library = booty.open();
    let mut steps = Vec::new();
    library.scan(&reader, |step| steps.push(step)).unwrap();
    assert_eq!((steps, reader.reads.load(Ordering::Relaxed)), (vec![ScanStep::Ready], 2));
    assert_eq!(titles(&library.games(&Filter::default())), ["Alpha", "Shared Title Pro"]);

    // What a Booty with other rules wrote is not believed.
    drop(library);
    let owner = Connection::open(booty.at("data/owner.db")).unwrap();
    assert_eq!(owner.execute("UPDATE file_cache SET facts=replace(facts, '[2,', '[1,')", []).unwrap(), 2);
    drop(owner);
    booty.open().scan(&reader, |_| {}).unwrap();
    assert_eq!(reader.reads.load(Ordering::Relaxed), 4);
}

#[test]
fn changed_and_removed_files_are_noticed() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA")]);
    let (library, _) = booty.scanned();
    booty.add("a.bin", "SHARED TITLE");
    fs::remove_file(booty.at("games/b.bin")).unwrap();
    let reader = Lines::default();
    library.scan(&reader, |_| {}).unwrap();
    assert_eq!(titles(&library.games(&Filter::default())), ["Shared Title"]);
    assert_eq!(reader.reads.load(Ordering::Relaxed), 1);
}

#[test]
fn a_missing_folder_leaves_the_shelf_alone() {
    let booty = Booty::new(&[("a.bin", "ALPHA")]);
    let (library, _) = booty.scanned();
    fs::rename(booty.at("games"), booty.at("away")).unwrap();
    assert!(library.scan(&Lines::default(), |_| {}).is_err());
    assert_eq!(titles(&library.games(&Filter::default())), ["Alpha"]);
}

#[test]
fn two_files_of_one_game_are_one_spine_and_the_sound_one_is_used() {
    let booty = Booty::new(&[("a/alpha.bin", "DAMAGED"), ("b.bin", "ALPHA"), ("c.bin", "ALPHA")]);
    let (library, report) = booty.scanned();
    let page = library.page(&ALPHA, JAPAN).unwrap().unwrap();
    assert!(!page.game.damaged);
    assert_eq!(page.files[0].path, booty.at("games/b.bin"));
    assert_eq!(page.files[2].damage, Some(Damage::CutShort));
    let inner = Path::new("a").join("alpha.bin").to_string_lossy().into_owned();
    assert_eq!(report.twice, [("Alpha".to_string(), vec!["b.bin".to_string(), "c.bin".into(), inner])]);
}

#[test]
fn damaged_files_are_shown_and_a_failing_card_is_tried_again() {
    let booty = Booty::new(&[("alpha.bin", "DAMAGED"), ("odd.bin", "CARD ERROR")]);
    let (library, report) = booty.scanned();
    assert_eq!(report.damaged, [("alpha.bin".to_string(), Damage::CutShort), ("odd.bin".into(), Damage::Unreadable)]);
    assert!(library.games(&Filter::default()).iter().all(|g| g.damaged));
    assert_eq!(library.random(&Filter::default()).unwrap(), None, "a damaged game is never picked");
    let reader = Lines::default();
    library.scan(&reader, |_| {}).unwrap();
    assert_eq!(reader.reads.load(Ordering::Relaxed), 1, "damage is remembered, a card error is not");
}

#[test]
fn an_unknown_file_goes_on_the_shelf_under_its_filename() {
    let booty = Booty::new(&[("The_Homebrew__Game.bin", "PLACEHOLDER\nNAOMI2 SOMETHING")]);
    let (library, report) = booty.scanned();
    let game = &library.games(&Filter::default())[0];
    assert_eq!((game.title.as_str(), game.letter, game.system), ("The Homebrew Game", 'H', Some(System::Naomi2)));
    assert_eq!(game.key, GameKey::File("The_Homebrew__Game.bin".into()));
    assert_eq!(report.unknown, ["The_Homebrew__Game.bin"]);
    library.set_favorite(&game.key, true).unwrap();
    assert!(library.page(&game.key, JAPAN).unwrap().unwrap().game.favorite);
}

#[test]
fn favorites_keep_their_order_and_remember_what_is_not_installed() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA"), ("Old1945.bin", "x")]);
    let (library, _) = booty.scanned();
    let [beta, missing, old] = [4, 2, 5].map(GameKey::Catalog);
    for key in [&ALPHA, &missing, &beta, &old, &beta] {
        library.set_favorite(key, true).unwrap();
    }
    assert_eq!(titles(&library.favorites()), ["Alpha", "The Beta", "1945"]);
    library.move_favorite(&old, Some(&ALPHA)).unwrap();
    library.move_favorite(&ALPHA, None).unwrap();
    library.set_favorite(&beta, false).unwrap();
    booty.add("s.bin", "SHARED TITLE");
    drop(library);
    let (library, _) = booty.scanned();
    assert_eq!(titles(&library.favorites()), ["1945", "Shared Title", "Alpha"], "back in its place once installed");
    assert_eq!(
        titles(&library.games(&Filter { favorites_only: true, ..Default::default() })),
        ["1945", "Alpha", "Shared Title"]
    );
}

#[test]
fn options_start_unlocked_and_are_kept() {
    const PRO: GameKey = GameKey::Catalog(3);
    let booty = Booty::new(&[("x.bin", TWO), ("a.bin", "ALPHA")]);
    let (library, _) = booty.scanned();
    assert_eq!(library.options(&PRO).unwrap(), Options { unlock: true, free_play: true, ..Default::default() });
    let mine = Options {
        unlock: false,
        free_play: false,
        mute_attract: true,
        settings: [("Damage".to_string(), "3".to_string())].into(),
    };
    library.set_options(&PRO, &mine).unwrap();
    drop(library);
    let (library, _) = booty.scanned();
    assert_eq!(library.options(&PRO).unwrap(), mine);
    // Nothing is on that the file cannot be given, whatever is saved.
    assert_eq!(library.options(&ALPHA).unwrap(), Options::default());
    let all = Options { unlock: true, free_play: true, mute_attract: true, ..Default::default() };
    library.set_options(&ALPHA, &all).unwrap();
    assert_eq!(library.options(&ALPHA).unwrap(), Options::default());
    library.set_options(&PRO, &Options { free_play: true, unlock: true, ..Default::default() }).unwrap();
    assert!(library.options(&PRO).unwrap().unlock);
    library.set_setting("auto_unlock", "0").unwrap();
    assert!(!library.options(&PRO).unwrap().unlock);
    assert_eq!(library.setting("theme").unwrap(), None);
}

#[test]
fn free_play_is_on_until_the_owner_turns_it_off() {
    const PRO: GameKey = GameKey::Catalog(3);
    let booty = Booty::new(&[("x.bin", TWO), ("a.bin", "ALPHA")]);
    let (library, _) = booty.scanned();
    assert!(library.options(&PRO).unwrap().free_play);
    assert!(!library.options(&ALPHA).unwrap().free_play, "its file cannot be given it");
    // One game can still want coins.
    library.set_options(&PRO, &Options { unlock: true, ..Options::default() }).unwrap();
    assert!(!library.options(&PRO).unwrap().free_play);
    library.set_options(&PRO, &Options { unlock: true, free_play: true, ..Options::default() }).unwrap();
    library.set_setting(booty_library::FREE_PLAY, "0").unwrap();
    assert!(!library.options(&PRO).unwrap().free_play, "that was the usual, not a choice of its own");
}

#[test]
fn history_is_an_order_and_counts_only_what_loaded() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA")]);
    let (library, _) = booty.scanned();
    let play = |key: &GameKey, result| {
        let id = library.start_play(key, None).unwrap();
        library.finish_play(id, result, Some(7_000_000)).unwrap();
        id
    };
    let beta = GameKey::Catalog(4);
    let first = play(&ALPHA, PlayResult::Loaded);
    play(&beta, PlayResult::Loaded);
    play(&ALPHA, PlayResult::Loaded);
    play(&beta, PlayResult::Failed);
    let last = library.start_play(&beta, None).unwrap();
    assert!(last > first);
    let history = library.history(2).unwrap();
    assert_eq!(history.iter().map(|p| (p.id, p.result)).collect::<Vec<_>>()[0], (last, PlayResult::Sending));
    assert_eq!(history[1].bytes_per_second, Some(7_000_000));
    assert_eq!(titles(&library.recent(10).unwrap()), ["Alpha", "The Beta"]);
    assert_eq!(library.page(&ALPHA, JAPAN).unwrap().unwrap().plays, 2);
}

#[test]
fn random_shows_every_game_before_repeating() {
    let booty = Booty::new(&[("a.bin", "ALPHA"), ("b.bin", "BETA"), ("s.bin", "SHARED TITLE"), ("Old1945.bin", "x")]);
    let (library, _) = booty.scanned();
    let mut last = None;
    for _ in 0..5 {
        let mut round = Vec::new();
        for _ in 0..4 {
            let game = library.random(&Filter::default()).unwrap().unwrap();
            assert_ne!(Some(&game.key), last.as_ref(), "never twice in a row");
            last = Some(game.key.clone());
            round.push(game.key);
        }
        round.sort();
        round.dedup();
        assert!(round.len() >= 3, "{round:?}");
    }
    let one = Filter { system: Some(System::Naomi2), ..Default::default() };
    assert_eq!(library.random(&one).unwrap().unwrap().title, "The Beta");
    assert_eq!(library.random(&one).unwrap().unwrap().title, "The Beta");
    assert_eq!(library.random(&Filter { system: Some(System::Chihiro), ..Default::default() }).unwrap(), None);
}

#[test]
fn cabinets_are_kept() {
    let booty = Booty::new(&[]);
    let library = booty.open();
    let mut cabinet = Cabinet {
        id: None,
        name: "New Net City".into(),
        system: System::Naomi,
        address: "10.0.0.2".into(),
        key_chip: true,
        skip_memory_check: false,
        region: None,
        monitor: None,
    };
    cabinet.id = Some(library.save_cabinet(&cabinet).unwrap());
    cabinet.address = "10.0.0.3".into();
    assert_eq!(library.save_cabinet(&cabinet).unwrap(), cabinet.id.unwrap());
    assert_eq!(library.cabinets().unwrap(), [cabinet.clone()]);
    library.start_play(&ALPHA, cabinet.id).unwrap();
    library.remove_cabinet(cabinet.id.unwrap()).unwrap();
    assert_eq!(library.history(1).unwrap()[0].cabinet, None, "history outlives the cabinet");
}

#[test]
fn a_damaged_owner_db_is_replaced_by_the_last_good_copy() {
    let booty = Booty::new(&[("a.bin", "ALPHA")]);
    assert_eq!(booty.open().owner_health(), &OwnerHealth::New);
    booty.open().set_favorite(&ALPHA, true).unwrap();
    assert_eq!(booty.open().owner_health(), &OwnerHealth::Good); // keeps a copy with the favorite in it

    for damage in [&b"not a database, not even close to one"[..], &[0u8; 5000][..], b""] {
        fs::write(booty.at("data/owner.db"), damage).unwrap();
        let (library, _) = booty.scanned();
        if damage.is_empty() {
            // SQLite takes an empty file for a new database, so the copy has to be preferred on purpose.
            assert_eq!(library.owner_health(), &OwnerHealth::Restored { set_aside: None });
        } else {
            let OwnerHealth::Restored { set_aside: Some(aside) } = library.owner_health() else {
                panic!("{:?}", library.owner_health())
            };
            assert_eq!(fs::read(aside).unwrap(), damage, "nothing is thrown away");
        }
        assert_eq!(titles(&library.favorites()), ["Alpha"]);
    }

    // Garbage in the middle of a real database.
    let path = booty.at("data/owner.db");
    let mut bytes = fs::read(&path).unwrap();
    let middle = bytes.len() / 2;
    bytes[4096..middle].fill(0xAA);
    fs::write(&path, bytes).unwrap();
    let library = booty.open();
    assert!(
        matches!(library.owner_health(), OwnerHealth::Restored { set_aside: Some(_) }),
        "{:?}",
        library.owner_health()
    );
}

#[test]
fn with_no_good_copy_it_starts_over_and_still_works() {
    let booty = Booty::new(&[]);
    fs::write(booty.at("data/owner.db"), "junk that is long enough to be read as a header, surely").unwrap();
    fs::write(booty.at("data/owner.backup.db"), "junk that is long enough to be read as a header, surely").unwrap();
    let library = booty.open();
    assert!(matches!(library.owner_health(), OwnerHealth::StartedOver { .. }), "{:?}", library.owner_health());
    library.set_favorite(&ALPHA, true).unwrap();
    drop(library);
    assert_eq!(booty.open().owner_health(), &OwnerHealth::Good);
}

#[test]
fn it_runs_without_a_place_to_save() {
    let booty = Booty::new(&[("a.bin", "ALPHA")]);
    fs::remove_dir_all(booty.at("data")).unwrap();
    fs::write(booty.at("data"), "a file where the folder should be").unwrap();
    let (library, _) = booty.scanned();
    assert!(matches!(library.owner_health(), OwnerHealth::NotSaving { .. }));
    library.set_favorite(&ALPHA, true).unwrap();
    assert_eq!(titles(&library.favorites()), ["Alpha"]);
}

#[test]
fn data_from_a_newer_booty_is_left_untouched() {
    let booty = Booty::new(&[]);
    drop(booty.open());
    let db = Connection::open(booty.at("data/owner.db")).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    drop(db);
    assert!(matches!(booty.open().owner_health(), OwnerHealth::NotSaving { .. }));
    let db = Connection::open(booty.at("data/owner.db")).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 99);
}

#[test]
fn a_wrong_catalog_is_an_error_not_a_crash() {
    let booty = Booty::new(&[]);
    let places =
        |catalog| Places { catalog, media: booty.at("media"), games: booty.at("games"), data: booty.at("data") };
    assert!(matches!(Library::open(places(booty.at("none.db"))), Err(CatalogError::Read(_))));
    fs::write(booty.at("junk.db"), "junk that is long enough to be read as a header, surely").unwrap();
    assert!(matches!(Library::open(places(booty.at("junk.db"))), Err(CatalogError::Read(_))));
    Connection::open(booty.at("old.db")).unwrap().pragma_update(None, "user_version", 1).unwrap();
    assert!(matches!(Library::open(places(booty.at("old.db"))), Err(CatalogError::Version(1))));
}

#[test]
fn a_background_scan_reports_from_its_own_thread() {
    let booty = Booty::new(&[("a.bin", "ALPHA")]);
    let library = Arc::new(booty.open());
    let result = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&result);
    library
        .scan_in_background(Arc::new(Lines::default()), |_| {}, move |report| *slot.lock().unwrap() = Some(report))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(result.lock().unwrap().take().unwrap().unwrap().games, 1);
    fn crosses_threads<T: Send + Sync + 'static>() {}
    crosses_threads::<(Library, Game, GamePage, SystemShelf)>();
}

#[test]
fn letters_are_grouped_evenly_to_fit_a_screen() {
    let files: Vec<(String, String)> = "aaaaabbbbbbccccdddeeeeeeeeee"
        .chars()
        .enumerate()
        .map(|(n, c)| (format!("{c}{n:02}.bin"), "x".into()))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let (library, _) = Booty::new(&files).scanned();
    let games = library.games(&Filter::default());
    let groups: Vec<(String, usize)> =
        letter_groups(&games, 11).into_iter().map(|g| (g.label, g.games.len())).collect();
    assert_eq!(groups, [("A–B".to_string(), 11), ("C–D".into(), 7), ("E".into(), 10)]);
    assert_eq!(letter_groups(&games, 3).len(), 5, "a letter too big for a screen is a group of its own");
    assert_eq!(letter_groups(&[], 3), []);
}

#[test]
fn several_hundred_files_scan_quickly() {
    let files: Vec<(String, String)> = (0..600).map(|n| (format!("game{n:03}.bin"), format!("UNKNOWN {n}"))).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let booty = Booty::new(&files);
    let library = booty.open();
    let reader = Lines::default();
    let time = |what: &str| {
        let start = std::time::Instant::now();
        library.scan(&reader, |_| {}).unwrap();
        let took = start.elapsed();
        println!("{what}: {took:?}");
        took
    };
    time("600 new files");
    let again = time("600 unchanged files");
    assert_eq!(reader.reads.load(Ordering::Relaxed), 600);
    assert!(again.as_secs() < 2, "{again:?}");
}

#[test]
fn a_games_own_settings_follow_the_region_and_each_other() {
    use booty_proto::Region::{Korea, Usa};
    let booty = Booty::new(&[("a.bin", "ALPHA\nSERIAL BBG0\nSETTINGS"), ("b.bin", "BETA\nSERIAL BBG0")]);
    let (library, _) = booty.scanned();
    let names = |settings: &[OwnSetting]| settings.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    let offered = |region| library.page(&ALPHA, region).unwrap().unwrap().takes.settings;
    let japan = [
        "Sound Mode",
        "Demo Sound Half",
        "Continue",
        "Difficulty",
        "Damage Level",
        "Timer Speed",
        "VM-Kit Type",
        "VM Write",
        "Game Speed",
        "Event",
        "Join-In",
    ];
    assert_eq!(names(&offered(JAPAN)), japan);
    assert_eq!(names(&offered(Usa)), japan.iter().filter(|n| !n.starts_with("VM")).copied().collect::<Vec<_>>());
    assert!(names(&offered(Korea)).contains(&"Voice Type".to_string()));
    let other = library.page(&GameKey::Catalog(4), JAPAN).unwrap().unwrap();
    assert!(other.takes.settings.is_empty(), "its file cannot be given settings");
    let stale = Options { settings: [("Difficulty".to_string(), "3".to_string())].into(), ..Options::default() };
    library.set_options(&GameKey::Catalog(4), &stale).unwrap();
    assert!(library.options(&GameKey::Catalog(4)).unwrap().settings.is_empty(), "the service would refuse them");

    let mut options = library.options(&ALPHA).unwrap();
    let chosen = [("Difficulty", "8 (Hard)"), ("Event", "On"), ("Continue", "Off"), ("Timer Speed", "Gone")];
    options.settings = chosen.map(|(name, value)| (name.to_string(), value.to_string())).into();
    library.set_options(&ALPHA, &options).unwrap();
    drop(library);
    let (library, _) = booty.scanned();
    let page = library.page(&ALPHA, JAPAN).unwrap().unwrap();
    assert_eq!(page.options, options, "kept as chosen");
    let find = |name: &str| page.takes.settings.iter().find(|s| s.name == name);
    let difficulty = find("Difficulty").unwrap();
    assert_eq!((difficulty.default.as_str(), difficulty.current.as_str()), ("2", "8 (Hard)"));
    assert_eq!(difficulty.choices, ["1 (Easy)", "2", "3", "4", "5", "6", "7", "8 (Hard)"]);
    assert_eq!(find("Timer Speed").unwrap().current, "2", "a choice there is no more");
    assert_eq!(find("Continue"), None, "an event has none");
}

#[test]
fn a_file_is_recognized_before_it_is_in_the_folder() {
    let booty = Booty::new(&[]);
    let library = booty.open();
    let look = |name: &str, text: &str| {
        let path = booty.at("dropped");
        fs::write(&path, text).unwrap();
        library.recognize(&path, name, &Lines::default())
    };
    let pro = look("x.bin", TWO).unwrap();
    assert_eq!((pro.key, pro.title.as_str()), (GameKey::Catalog(3), "Shared Title Pro"), "by its fingerprint");
    let other = look("My_Game.bin", "HOME MADE").unwrap();
    assert_eq!((other.key, other.title.as_str(), other.system), (GameKey::File("My_Game.bin".into()), "My Game", None));
    let broken = look("alpha.bin", "DAMAGED").unwrap();
    assert_eq!((broken.key, broken.damage), (GameKey::Catalog(1), Some(Damage::CutShort)));
    assert!(look("alpha.bin", "CARD ERROR").is_err());
    assert!(library.games(&Filter::default()).is_empty());
}

#[test]
fn the_art_list_has_what_the_screens_show() {
    let booty = Booty::new(&[]);
    let db = Connection::open(booty.at("booty.db")).unwrap();
    db.execute_batch(
        "UPDATE media SET bytes=7, sha1='AB', source_id=CASE source WHEN 'igdb' THEN source_id ELSE '12/'||kind END;
         INSERT INTO game_sources VALUES(1,'screenscraper','56','12',NULL);
         INSERT INTO media(id,game_id,kind,path,source,source_id,width,height,bytes,sha1,position,is_primary)
           VALUES(6,1,'logo','media/screenscraper/other.png','screenscraper','12/other',9,9,7,'AB',1,0);",
    )
    .unwrap();
    drop(db);
    let art = booty.open().art().unwrap();
    let paths: Vec<_> = art[&1].iter().map(|a| a.path.to_str().unwrap()).collect();
    let all = ["igdb/cover.jpg", "igdb/first.jpg", "screenscraper/gone.png", "igdb/second.jpg", "screenscraper/1.mp4"];
    assert_eq!(paths, all, "the second logo is never shown");
    let (cover, clip) = (&art[&1][0], &art[&1][4]);
    assert_eq!((cover.from.clone(), cover.sha1.as_str()), (ArtFrom::Igdb { image: "a".into(), cover: true }, "ab"));
    let from = ArtFrom::ScreenScraper { platform: "56".into(), game: "12".into(), media: "gameplay".into() };
    assert_eq!((&clip.from, clip.bytes), (&from, 7));
    assert_eq!(clip.clip.as_ref().unwrap().poster.as_ref().unwrap().to_str(), Some("posters/one.jpg"));
    // A game may show another version's picture.
    assert_eq!(art[&5].iter().map(|a| &a.path).collect::<Vec<_>>(), [&cover.path]);
}
