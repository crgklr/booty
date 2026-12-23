use super::{
    Desk,
    made_up::{game, zip},
    names, titles,
};
use crate::{AddStep, Cancel, Card, CardProblem, OpenProblem, Outfit, Refused, Setup, Stopped};
use std::{fs, path::PathBuf};

fn add(card: &Card, dropped: &[PathBuf]) -> crate::AddReport {
    card.add(dropped, &Cancel::new(), &mut |_| {})
}

#[test]
fn games_are_known_by_what_is_inside() {
    let desk = Desk::new();
    let alpha = game("ALPHA", 900_000, 0);
    let files = [
        desk.drop("whatever.dat", &alpha),
        desk.drop("gamma.bin", &[7; 9000]),
        desk.drop("home made .bin", &game("NEVER SEEN", 9000, 0)),
    ];
    let card = desk.card();
    let mut steps = Vec::new();
    let report = card.add(&files, &Cancel::new(), &mut |step| steps.push(step));
    assert_eq!((report.refused, report.stopped), (vec![], None));
    let added: Vec<_> = report.added.iter().map(|a| (a.title.as_str(), a.known, a.file.as_str())).collect();
    let all =
        [("Alpha", true, "whatever.dat.bin"), ("Gamma", true, "gamma.bin"), ("home made", false, "home made.bin")];
    assert_eq!(added.iter().map(|a| (a.1, a.2)).collect::<Vec<_>>(), all.map(|a| (a.1, a.2)));
    assert_eq!((added[0].0, added[1].0), ("Alpha", "Gamma"));
    assert_eq!(fs::read(desk.at("sd/Games/whatever.dat.bin")).unwrap(), alpha);
    assert_eq!(fs::read(&files[0]).unwrap(), alpha, "the person's own file is as it was");
    assert_eq!(desk.games().len(), 3, "no leftovers");
    assert!(matches!(steps[0], AddStep::Looking { found: 0 }));
    let most = steps
        .iter()
        .filter_map(|s| if let AddStep::Copying { written, total, .. } = s { Some((*written, *total)) } else { None })
        .next_back();
    assert_eq!(most, Some((918_000, 918_000)));
    // Another app, another day: it is all still known.
    drop(card);
    let card = desk.card();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!(titles(&card)[..2], ["Alpha", "Gamma"]);
}

#[test]
fn each_problem_is_said_plainly_and_stops_nothing() {
    let desk = Desk::new();
    let alpha = game("ALPHA", 9000, 0);
    let mut torn = zip(&[("beta.bin", &game("BETA", 90_000, 0))]);
    let middle = torn.len() / 2;
    torn[middle] ^= 0xFF;
    let files = [
        desk.drop("a.bin", &alpha),
        desk.drop("same.bin", &alpha),
        desk.drop("short.bin", &game("BETA", 0x1800, 0)),
        desk.drop("empty.bin", &[]),
        desk.drop("letter.txt", b"hello"),
        desk.drop("notes.bin", &[1; 5000]),
        desk.drop("x.7z", b"7z\xBC\xAF\x27\x1C...."),
        desk.drop("torn.zip", &torn),
        desk.drop("cut.zip", &zip(&[("beta.bin", &game("BETA", 90_000, 0))])[..400]),
        desk.drop("papers.zip", &zip(&[("readme.txt", b"hello")])),
        desk.at("home/not there.bin"),
        desk.drop("b.bin", &game("BETA", 9000, 0)),
    ];
    let report = add(&desk.card(), &files);
    let why: Vec<_> = report.refused.iter().map(|r| (r.from.as_str(), r.why.clone())).collect();
    let mut expected = vec![
        ("letter.txt", Refused::NotAGame),
        ("x.7z", Refused::PackedOtherwise),
        ("cut.zip", Refused::BadZip),
        ("papers.zip", Refused::Empty),
        ("not there.bin", Refused::Unreadable),
        ("same.bin", Refused::AlreadyThere { title: "Alpha".into() }),
        ("short.bin", Refused::Damaged { title: Some("Beta: The Second".into()) }),
        ("empty.bin", Refused::Damaged { title: None }),
        ("notes.bin", Refused::NotAGame),
        ("torn.zip: beta.bin", Refused::Damaged { title: None }),
    ];
    let sort = |list: &mut Vec<(&str, Refused)>| list.sort_by_key(|(from, _)| from.to_string());
    let mut why = why;
    sort(&mut why);
    sort(&mut expected);
    assert_eq!(why, expected);
    assert_eq!(report.added.len(), 2);
    assert_eq!(desk.games(), ["a.bin", "b.bin"]);
}

#[test]
fn folders_and_zip_files_are_looked_through() {
    let desk = Desk::new();
    desk.drop("lot/one/alpha.bin", &game("ALPHA", 9000, 0));
    desk.drop("lot/holiday.jpg", b"not a game");
    desk.drop("lot/.hidden.bin", &game("ALPHA", 9000, 9));
    let inside =
        [("deep/beta.rom", &game("BETA", 700_000, 0)[..]), ("__MACOSX/._beta.rom", b"junk"), ("read me.txt", b"hi")];
    desk.drop("lot/beta.zip", &zip(&inside));
    fs::create_dir(desk.at("home/nothing")).unwrap();
    let card = desk.card();
    let report = add(&card, &[desk.at("home/lot"), desk.at("home/nothing")]);
    assert_eq!(report.added.iter().map(|a| a.from.as_str()).collect::<Vec<_>>(), ["beta.zip: beta.rom", "alpha.bin"]);
    assert_eq!(report.refused.len(), 1);
    assert_eq!((report.refused[0].from.as_str(), &report.refused[0].why), ("nothing", &Refused::Empty));
    assert_eq!(fs::read(desk.at("sd/Games/beta.rom.bin")).unwrap(), game("BETA", 700_000, 0));
    let again = add(&card, &[desk.at("home/lot")]);
    assert_eq!((again.added.len(), again.refused.len()), (0, 2));
}

#[test]
fn what_is_on_a_network_place_is_told_from_a_file_that_is_gone() {
    let desk = Desk::new();
    let report = add(&desk.card(), &["smb://nas/games/alpha.bin".into(), desk.at("home/gone.bin")]);
    assert!(report.added.is_empty());
    let why: Vec<_> = report.refused.iter().map(|d| (d.from.as_str(), &d.why)).collect();
    assert_eq!(why, [("alpha.bin", &Refused::Elsewhere), ("gone.bin", &Refused::Unreadable)]);
}

#[test]
fn another_version_is_kept_beside_the_first() {
    let desk = Desk::new();
    let card = desk.card();
    add(&card, &[desk.drop("alpha.bin", &game("ALPHA", 9000, 0))]);
    let report = add(&card, &[desk.drop("alpha.bin", &game("ALPHA", 9000, 1))]);
    assert_eq!((report.added[0].file.as_str(), report.added[0].another_version), ("alpha (2).bin", true));
    assert_eq!(
        (titles(&card), desk.games()),
        (vec!["Alpha".to_owned()], vec!["alpha (2).bin".to_owned(), "alpha.bin".to_owned()])
    );
}

#[test]
fn cancelling_leaves_whole_files_only() {
    let desk = Desk::new();
    let files = [desk.drop("a.bin", &game("ALPHA", 900_000, 0)), desk.drop("b.bin", &game("BETA", 900_000, 0))];
    let cancel = Cancel::new();
    let report = desk.card().add(&files, &cancel, &mut |step| {
        if matches!(step, AddStep::Copying { done: 1, written, .. } if written > 900_000) {
            cancel.cancel();
        }
    });
    assert_eq!((report.added.len(), report.stopped), (1, Some(Stopped::Cancelled)));
    assert_eq!(desk.games(), ["a.bin"]);
}

#[test]
fn an_sd_card_pulled_out_while_copying_can_be_carried_on_from() {
    let desk = Desk::new();
    desk.can_be_pulled_out();
    let files = [desk.drop("a.bin", &game("ALPHA", 900_000, 0)), desk.drop("b.bin", &game("BETA", 900_000, 0))];
    let card = desk.card();
    let report = card.add(&files, &Cancel::new(), &mut |step| {
        if matches!(step, AddStep::Copying { done: 1, written, .. } if written > 900_000) && desk.at("sd").exists() {
            desk.pull_out();
        }
    });
    assert_eq!((report.added.len(), report.stopped), (1, Some(CardProblem::Gone.into())));
    assert_eq!(card.space(), Err(CardProblem::Gone));
    assert_eq!(names(&desk.at("pocket/Games")).len(), 2, "one game and one leftover");
    desk.put_in();
    let report = add(&card, &files);
    assert_eq!((report.added.len(), report.refused.len(), report.stopped), (1, 1, None));
    assert_eq!(desk.games(), ["a.bin", "b.bin"]);
}

/// `/dev/shm` is a small drive of its own in the build box.
#[test]
#[cfg(target_os = "linux")]
fn a_full_sd_card_is_said_before_and_during_copying() {
    let shm = std::path::Path::new("/dev/shm");
    let free = fs4::available_space(shm).unwrap_or(0);
    if !(8_000_000..200_000_000).contains(&free) {
        println!("SKIPPED: /dev/shm is not a small drive here");
        return;
    }
    let desk = Desk::new();
    let small = tempfile::tempdir_in(shm).unwrap();
    fs::create_dir(small.path().join("Games")).unwrap();
    let card = desk.card_at(small.path(), "http://127.0.0.1:1/");
    let fill = |leave: u64| {
        let free = fs4::available_space(shm).unwrap();
        fs::write(small.path().join(format!("filler {leave}")), vec![1; (free - leave) as usize]).unwrap();
    };
    fill(7_000_000);
    let large = desk.drop("a.bin", &game("ALPHA", 5_000_000, 0));
    let report = add(&card, std::slice::from_ref(&large));
    assert!(
        matches!(&report.refused[0].why, Refused::TooBig { title, needs: 5_000_000, free } if title == "Alpha" && *free < 3_100_000)
    );
    // Something else fills it while Booty is copying.
    let fits = desk.drop("b.bin", &game("BETA", 2_500_000, 0));
    let mut filled = false;
    let report = card.add(&[fits], &Cancel::new(), &mut |step| {
        if matches!(step, AddStep::Copying { written: 500_000.., .. }) && !filled {
            filled = true;
            fill(0);
        }
    });
    assert_eq!(report.stopped, Some(CardProblem::Full.into()));
    assert!(names(&small.path().join("Games")).is_empty(), "no leftovers");
}

#[test]
fn only_a_booty_sd_card_opens() {
    let desk = Desk::new();
    let setup = Setup { catalog: desk.at("booty.db"), cache: desk.at("cache") };
    assert_eq!(Card::open(&desk.at("home"), &setup).err(), Some(OpenProblem::NotBooty));
    let broken = Setup { catalog: desk.drop("bad.db", b"nonsense"), ..setup };
    assert!(matches!(Card::open(&desk.at("sd"), &broken), Err(OpenProblem::Catalog(_))));
}

/// No false alarm about a cut-off file, on real games where there are any.
#[test]
fn real_games_are_not_taken_for_damaged() {
    let Some(folder) = std::env::var_os("BOOTY_TEST_ROMS").map(PathBuf::from).filter(|p| p.exists()) else {
        println!("SKIPPED: BOOTY_TEST_ROMS is not set");
        return;
    };
    let (found, _) = crate::dropped::look(&folder, &|| true);
    assert!(!found.is_empty());
    for game in &found {
        let crate::dropped::Place::File(path) = &game.place else { continue };
        assert!(!crate::dropped::is_cut_short(path).unwrap(), "{}", game.from);
    }
    println!("{} games", found.len());
}
