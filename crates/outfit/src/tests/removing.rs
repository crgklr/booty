use super::{Desk, made_up::game, names, titles};
use crate::{Cancel, Card, CardProblem, GameKey, Outfit, RemoveReport, Stopped, drive::Drive};
use std::{fs, path::PathBuf};

const ALPHA: GameKey = GameKey::Catalog(1);
const BETA: GameKey = GameKey::Catalog(2);

/// Alpha, twice, and Beta, with all their art: one picture is in both.
fn full() -> (Desk, Card) {
    let desk = Desk::new();
    for (name, title, size) in [("a.bin", "ALPHA", 9000), ("a newer.bin", "ALPHA", 9900), ("b.bin", "BETA", 9000)] {
        fs::write(desk.at("sd/Games").join(name), game(title, size, 0)).unwrap();
    }
    let art = |game, kind, path| desk.has_art(game, kind, path, ("igdb", path), (60, 80), b"picture");
    let both = art(1, "cover", "igdb/both.jpg");
    art(1, "screenshot", "igdb/alpha.jpg");
    art(2, "screenshot", "igdb/beta.jpg");
    let clip = desk.has_art(1, "gameplay", "screenscraper/11.mp4", ("screenscraper", "11/video"), (64, 48), b"clip");
    desk.has_clip(clip, (500, 1900), "posters/still.jpg");
    let db = rusqlite::Connection::open(desk.at("booty.db")).unwrap();
    for id in [1, 2] {
        db.execute("INSERT INTO crops VALUES(?,'cover',?,0,0,1,1,'rule')", [id, both]).unwrap();
    }
    for path in ["igdb/both.jpg", "igdb/alpha.jpg", "igdb/beta.jpg", "screenscraper/11.mp4", "posters/still.jpg"] {
        let path = desk.at("sd/Art").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "art").unwrap();
    }
    let card = desk.card();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!(titles(&card), ["Alpha", "Beta: The Second"]);
    (desk, card)
}

fn art(desk: &Desk) -> Vec<String> {
    names(&desk.at("sd/Art"))
}

fn remove(card: &Card, games: &[GameKey]) -> RemoveReport {
    card.remove(games, &Cancel::new(), &mut |_| {})
}

#[test]
fn a_game_goes_with_all_its_files_and_the_art_only_it_has() {
    let (desk, card) = full();
    let beta = fs::read(desk.at("sd/Games/b.bin")).unwrap();
    assert_eq!(remove(&card, &[ALPHA]), RemoveReport { removed: vec![ALPHA], stopped: None });
    assert_eq!(titles(&card), ["Beta: The Second"]);
    assert_eq!(
        (desk.games(), art(&desk)),
        (vec!["b.bin".into()], vec!["igdb/beta.jpg".into(), "igdb/both.jpg".into()])
    );
    assert_eq!(fs::read(desk.at("sd/Games/b.bin")).unwrap(), beta);
    // Now nobody else shows that picture.
    remove(&card, &[BETA]);
    assert_eq!((desk.games(), art(&desk)), (vec![], vec![]));
}

#[test]
fn several_go_at_once_and_what_is_no_game_stays() {
    let (desk, card) = full();
    fs::create_dir(desk.at("sd/Games/more")).unwrap();
    fs::write(desk.at("sd/Games/more/Home Made.bin"), game("NEVER SEEN", 9000, 0)).unwrap();
    fs::write(desk.at("sd/Games/notes.txt"), "mine").unwrap();
    // Put there by hand, and never looked at before it goes.
    let all = card.scan(&Cancel::new(), &mut |_| {}).unwrap().games;
    fs::write(desk.at("sd/Games/a third.bin"), game("ALPHA", 9990, 0)).unwrap();
    let keys: Vec<GameKey> = all.into_iter().map(|game| game.key).collect();
    let mut steps = Vec::new();
    let report = card.remove(&keys, &Cancel::new(), &mut |step| steps.push((step.title, step.done, step.of)));
    assert_eq!((report.removed.len(), report.stopped), (3, None));
    assert_eq!(steps.iter().map(|step| (step.1, step.2)).collect::<Vec<_>>(), [(0, 3), (1, 3), (2, 3)]);
    assert_eq!((desk.games(), art(&desk)), (vec!["notes.txt".into()], vec![]));
    // Asked again, there is nothing to do.
    assert_eq!(remove(&card, &keys).stopped, None);
}

#[test]
fn a_file_that_is_marked_read_only_goes_too() {
    let (desk, card) = full();
    let file = desk.at("sd/Games/b.bin");
    // How a Mac shows that mark on an SD card.
    if cfg!(target_os = "macos") {
        assert!(std::process::Command::new("chflags").arg("uchg").arg(&file).status().unwrap().success());
    } else {
        let mut marks = fs::metadata(&file).unwrap().permissions();
        marks.set_readonly(true);
        fs::set_permissions(&file, marks).unwrap();
    }
    assert_eq!(remove(&card, &[BETA]), RemoveReport { removed: vec![BETA], stopped: None });
    assert_eq!(desk.games(), ["a newer.bin", "a.bin"]);
}

#[test]
fn a_version_that_looks_like_the_one_that_goes_stays_what_it_is() {
    let (desk, _card) = full();
    let db = rusqlite::Connection::open(desk.at("booty.db")).unwrap();
    db.execute_batch(
        "INSERT INTO inside_titles VALUES('twins',1,'list',0,'two sources',NULL),('twins',2,'list',1,'two sources',NULL);
         INSERT INTO known_files VALUES('Beta 2.bin',2,NULL);",
    )
    .unwrap();
    for name in ["a.bin", "a newer.bin", "b.bin"] {
        fs::remove_file(desk.at("sd/Games").join(name)).unwrap();
    }
    let second = game("TWINS", 9900, 0);
    fs::write(desk.at("sd/Games/x.bin"), game("TWINS", 9000, 0)).unwrap();
    fs::write(desk.at("sd/Games/y.bin"), &second).unwrap();
    let card = desk.card();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!(titles(&card), ["Alpha", "Beta: The Second"]);

    assert_eq!(remove(&card, &[ALPHA]), RemoveReport { removed: vec![ALPHA], stopped: None });
    assert_eq!((titles(&card), desk.games()), (vec!["Beta: The Second".into()], vec!["beta 2.bin".into()]));
    assert_eq!(fs::read(desk.at("sd/Games/beta 2.bin")).unwrap(), second);
    assert_eq!(art(&desk), ["igdb/beta.jpg", "igdb/both.jpg"]);
}

#[test]
fn cancelling_leaves_the_next_games_whole() {
    let (desk, card) = full();
    let cancel = Cancel::new();
    let report = card.remove(&[BETA, ALPHA], &cancel, &mut |_| cancel.cancel());
    assert_eq!(report, RemoveReport { removed: vec![BETA], stopped: Some(Stopped::Cancelled) });
    assert_eq!((desk.games().len(), art(&desk).len()), (2, 4));
}

#[test]
fn an_sd_card_that_comes_out_keeps_each_game_whole_or_not_at_all() {
    let (desk, card) = full();
    desk.can_be_pulled_out();
    let report = card.remove(&[BETA, ALPHA], &Cancel::new(), &mut |step| {
        if step.done == 1 {
            desk.pull_out();
        }
    });
    assert_eq!(report.stopped, Some(CardProblem::Gone.into()));
    desk.put_in();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!((titles(&card), desk.games().len(), art(&desk).len()), (vec!["Alpha".into()], 2, 4));
}

#[test]
fn a_removal_that_was_cut_short_ends_when_the_sd_card_is_opened_again() {
    let (desk, card) = full();
    // As it is when the SD card comes out right after both files of Alpha were set aside.
    let drive = Drive::at(&desk.at("sd")).unwrap();
    let files = ["a.bin", "a newer.bin"].map(|name| desk.at("sd/Games").join(name));
    drive.set_aside(&files, 1).unwrap();
    assert_eq!((desk.games().len(), drive.half_removed()), (3, vec![1, 1]));
    drop(card);
    let card = desk.card();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!(titles(&card), ["Beta: The Second"]);
    assert_eq!(
        (desk.games(), art(&desk)),
        (vec!["b.bin".into()], vec!["igdb/beta.jpg".into(), "igdb/both.jpg".into()])
    );
}

#[test]
fn a_game_that_is_back_keeps_its_art() {
    let (desk, card) = full();
    let drive = Drive::at(&desk.at("sd")).unwrap();
    drive.set_aside(&[desk.at("sd/Games/a.bin")], 1).unwrap();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!((desk.games(), art(&desk).len()), (vec!["a newer.bin".into(), "b.bin".into()], 5));
}

#[test]
fn a_file_that_will_not_go_keeps_the_whole_game() {
    let (desk, _card) = full();
    let drive = Drive::at(&desk.at("sd")).unwrap();
    // No system takes this name.
    let files = [desk.at("sd/Games/a.bin"), desk.at("sd/Games/not there.bin"), PathBuf::from("a\0b")];
    assert!(matches!(drive.set_aside(&files, 1), Err(CardProblem::Failing(_))));
    assert_eq!(desk.games(), ["a newer.bin", "a.bin", "b.bin"]);
}
