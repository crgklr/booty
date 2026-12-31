use super::*;
use booty_cardmaker::{Download, Refusal, Sha256, Source, Volume};
use booty_outfit::{Added, ArtWanted, Cancel, GameKey, Outfit, RemoveReport, pretend};

const NOW: Duration = Duration::ZERO;

fn drive(name: &str, insertion: u64, booty: bool) -> Drive {
    let volumes: &[&str] = if booty { &["PI-SYSTEM", "BOOTY GAMES"] } else { &["PHOTOS"] };
    Drive {
        id: DriveId {
            path: "/dev/sdz".into(),
            size: 64_000_000_000,
            model: name.into(),
            serial: String::new(),
            insertion,
        },
        name: name.into(),
        volumes: volumes.iter().map(|v| Volume { name: (*v).into(), mounted: None }).collect(),
    }
}

fn file() -> Download {
    Download { from: Source::Web("https://example.com/x".into()), sha256: Sha256([0; 32]) }
}

fn newest() -> Release {
    Release { image: Some(file()), update: Some((file(), "0.2.0".into())), ..Release::default() }
}

fn too_new() -> Release {
    Release { beyond: Some("0.3.0".into()), ..Release::default() }
}

fn flow() -> Flow {
    let mut flow = Flow::new(true, true);
    assert!(news(&mut flow, News::Newest(Ok(newest()))).is_empty());
    flow.login = Some(Some("me".into()));
    flow
}

fn news(flow: &mut Flow, news: News) -> Orders {
    flow.news(news, NOW)
}

/// A shelf as the outfit would give it, with this many games.
fn shelf(games: usize) -> Shelf {
    pretend::Card::new("/nowhere", games, NOW).scan(&Cancel::new(), &mut |_| ()).unwrap()
}

fn done(games: usize) -> Shelf {
    Shelf { wanted: ArtWanted::default(), ..shelf(games) }
}

/// An open Booty SD card at rest, with all its art.
fn on_the_shelf(games: usize) -> Flow {
    let mut flow = flow();
    let card = drive("A", 1, true);
    assert_eq!(news(&mut flow, News::Drives(vec![card.clone()])), [Order::Open(card)]);
    assert!(news(&mut flow, opened("0.2.0")).is_empty());
    assert!(news(&mut flow, News::Scanned(Ok(done(games)))).is_empty());
    assert_eq!((&flow.scene, &card_of(&flow).work), (&Scene::Shelf, &Work::Resting));
    flow
}

fn opened(version: &str) -> News {
    News::Opened(Ok(Opened { space: None, version: Some(version.into()) }))
}

fn card_of(flow: &Flow) -> &Card {
    flow.card.as_ref().unwrap()
}

fn added(name: &str) -> Added {
    Added {
        from: name.into(),
        key: GameKey::Catalog(1),
        title: name.into(),
        system: None,
        known: true,
        file: name.into(),
        another_version: false,
    }
}

fn refused(name: &str, why: Refused) -> Dropped {
    Dropped { from: name.into(), why }
}

fn files(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn making(flow: &mut Flow, stage: Stage) {
    news(flow, News::Making(Progress { stage, done: 1, total: 2 }));
}

#[test]
fn nothing_is_erased_without_asking_about_that_very_drive() {
    let mut flow = flow();
    let (a, b) = (drive("A", 1, false), drive("B", 2, false));
    assert!(news(&mut flow, News::Drives(vec![a.clone(), b.clone()])).is_empty());
    assert_eq!(flow.scene, Scene::Pick);
    assert!(flow.pick(1).is_empty());
    assert_eq!(flow.scene, Scene::Erase(b.clone()));
    assert_eq!(flow.erase_it(), [Order::Make(b, file())]);
}

#[test]
fn an_sd_card_swapped_during_the_question_is_not_erased() {
    let mut flow = flow();
    news(&mut flow, News::Drives(vec![drive("A", 1, false)]));
    flow.pick(0);
    news(&mut flow, News::Drives(vec![drive("A", 2, false)]));
    assert_eq!(flow.scene, Scene::Pick);
    assert!(flow.erase_it().is_empty());
}

#[test]
fn the_only_booty_sd_card_is_opened_at_once() {
    let mut flow = flow();
    let booty = drive("B", 2, true);
    assert_eq!(news(&mut flow, News::Drives(vec![drive("A", 1, false), booty.clone()])), [Order::Open(booty)]);
    let mut flow = self::flow();
    assert!(news(&mut flow, News::Drives(vec![drive("A", 1, true), drive("B", 2, true)])).is_empty());
    assert_eq!(flow.scene, Scene::Pick);
}

#[test]
fn a_made_sd_card_is_opened_under_its_new_name() {
    let mut flow = flow();
    news(&mut flow, News::Drives(vec![drive("A", 1, false)]));
    flow.pick(0);
    flow.erase_it();
    making(&mut flow, Stage::Writing);
    news(&mut flow, News::Drives(vec![]));
    assert!(matches!(flow.scene, Scene::Making { .. }), "the drive may be away while it is written");
    let new = drive("A", 9, true).id;
    let orders = news(&mut flow, News::Made(Ok(new.clone())));
    assert!(matches!(&orders[..], [Order::Open(d)] if d.id == new));
}

#[test]
fn stopping_before_writing_harms_nothing_and_after_it_says_so() {
    for (stage, harmed) in [(Stage::Downloading, false), (Stage::Asking, false), (Stage::Writing, true)] {
        let mut flow = flow();
        news(&mut flow, News::Drives(vec![drive("A", 1, false)]));
        flow.pick(0);
        flow.erase_it();
        making(&mut flow, stage);
        assert_eq!(flow.stop_making(), [Order::Stop]);
        news(&mut flow, News::Made(Err(Problem::Canceled)));
        let said = matches!(flow.scene, Scene::Failed { failure: Failure::Unfinished, .. });
        assert_eq!(said, harmed, "{stage:?}");
        if harmed {
            news(&mut flow, News::Drives(vec![]));
            assert!(matches!(flow.scene, Scene::Failed { .. }), "still said after it is out");
            news(&mut flow, News::Drives(vec![drive("A", 2, false)]));
        }
        assert_eq!(flow.scene, Scene::Pick);
    }
}

#[test]
fn every_failure_can_be_tried_again_or_left() {
    for problem in [
        Problem::BadCard,
        Problem::Offline,
        Problem::NotAllowed,
        Problem::Refused(Refusal::NotRemovable),
        Problem::Busy,
    ] {
        let mut flow = flow();
        let a = drive("A", 1, false);
        news(&mut flow, News::Drives(vec![a.clone()]));
        flow.pick(0);
        flow.erase_it();
        news(&mut flow, News::Made(Err(problem.clone())));
        if problem == Problem::BadCard {
            assert_eq!(flow.keep(), [Order::Make(a, file())]);
            news(&mut flow, News::Made(Err(problem)));
            assert!(flow.again().is_empty());
            assert_eq!(flow.scene, Scene::PutIn, "this one is no use");
        } else {
            assert_eq!(flow.again(), [Order::Make(a, file())]);
            news(&mut flow, News::Made(Err(problem)));
            flow.keep();
            assert_eq!(flow.scene, Scene::Pick);
        }
    }
}

#[test]
fn without_a_booty_to_write_nobody_is_asked_to_erase() {
    let mut flow = Flow::new(false, true);
    news(&mut flow, News::Drives(vec![drive("A", 1, false)]));
    flow.pick(0);
    assert!(matches!(flow.scene, Scene::Failed { failure: Failure::NoImage, .. }));
    assert!(flow.again().is_empty());
}

#[test]
fn games_are_copied_and_then_their_art_comes() {
    let mut flow = on_the_shelf(2);
    assert_eq!(flow.drop_files(files(&["a.bin"])), [Order::Add(files(&["a.bin"]))]);
    // Dropped during that: it waits its turn.
    assert!(flow.drop_files(files(&["b.bin"])).is_empty());
    let report = AddReport { added: vec![added("a")], ..Default::default() };
    let orders = news(&mut flow, News::Added(report.clone(), shelf(3), None));
    assert_eq!(orders, [Order::Add(files(&["b.bin"])), Order::Art]);
    assert!(news(&mut flow, News::ArtDone(ArtReport::default(), done(3), None)).is_empty());
    assert_eq!(news(&mut flow, News::Added(report, shelf(4), None)), [Order::Art]);
    let end = ArtReport { stopped: vec![Stopped::DayUsedUp(booty_outfit::Limit::Requests)], ..Default::default() };
    assert!(news(&mut flow, News::ArtDone(end, shelf(4), None)).is_empty(), "it is not asked for again");
    assert!(matches!(card_of(&flow).notice, Some(Notice::Tomorrow { .. })));
}

#[test]
fn games_and_art_come_at_the_same_time() {
    let mut flow = on_the_shelf(2);
    let coming =
        |title: &str| News::Art(ArtStep::Coming { title: title.into(), done: 0, of: 9, bytes: 5, total: 9 }, None);
    flow.drop_files(files(&["a.bin", "b.bin"]));
    news(&mut flow, News::Adding(AddStep::Reading { file: "a.bin".into(), done: 0, of: 2 }, None));
    // The first is there, and its art starts while the second is copied.
    assert_eq!(news(&mut flow, News::Adding(AddStep::Added(added("a")), Some(shelf(3)))), [Order::Art]);
    assert!(news(&mut flow, coming("a")).is_empty());
    assert!(matches!(card_of(&flow).work, Work::Copying { .. }), "the copying is what is shown");
    assert!(flow.eject().is_empty(), "not while copying");
    // One at a time: the art of the second is asked for when that of the first has ended.
    assert!(news(&mut flow, News::Adding(AddStep::Added(added("b")), Some(shelf(4)))).is_empty());
    let report = AddReport { added: vec![added("a"), added("b")], ..Default::default() };
    assert!(news(&mut flow, News::Added(report, shelf(4), None)).is_empty());
    assert!(matches!(&card_of(&flow).work, Work::Art { title, bytes: 5, .. } if title == "a"));
    assert_eq!(news(&mut flow, News::ArtDone(ArtReport::default(), shelf(4), None)), [Order::Art]);
    assert_eq!(flow.take_added(), None);
    // Another drop does not stop it.
    assert_eq!(flow.drop_files(files(&["c.bin"])), [Order::Add(files(&["c.bin"]))]);
    assert_eq!(flow.stop(), [Order::StopAdding]);
    let end = AddReport { stopped: Some(Stopped::Cancelled), ..Default::default() };
    assert!(news(&mut flow, News::Added(end, shelf(4), None)).is_empty());
    assert!(matches!(card_of(&flow).work, Work::Art { .. }) && !card_of(&flow).stopping);
    assert!(news(&mut flow, News::ArtDone(ArtReport::default(), done(4), None)).is_empty());
    assert_eq!((flow.take_added(), &card_of(&flow).work), (Some(2), &Work::Resting));
}

#[test]
fn art_that_ends_early_waits_for_the_end_of_the_copying() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin", "b.bin", "c.bin"]));
    assert_eq!(news(&mut flow, News::Adding(AddStep::Added(added("a")), Some(shelf(3)))), [Order::Art]);
    // The games still to come need the room.
    let end = ArtReport { stopped: vec![Stopped::Cancelled], ..Default::default() };
    assert!(news(&mut flow, News::ArtDone(end, shelf(3), None)).is_empty());
    assert!(news(&mut flow, News::Adding(AddStep::Added(added("b")), Some(shelf(4)))).is_empty());
    let report = AddReport { added: vec![added("a"), added("b"), added("c")], ..Default::default() };
    assert_eq!(news(&mut flow, News::Added(report, shelf(5), None)), [Order::Art]);
}

#[test]
fn closing_and_pulling_out_end_both() {
    for pulled in [false, true] {
        let mut flow = on_the_shelf(2);
        flow.drop_files(files(&["a.bin", "b.bin"]));
        news(&mut flow, News::Adding(AddStep::Added(added("a")), Some(shelf(3))));
        let orders = if pulled { news(&mut flow, News::Drives(vec![])) } else { flow.close() };
        assert_eq!(orders, [Order::Stop]);
        let (one, other) = (
            News::Added(AddReport { stopped: Some(Stopped::Cancelled), ..Default::default() }, shelf(3), None),
            News::ArtDone(ArtReport { stopped: vec![Stopped::Cancelled], ..Default::default() }, shelf(3), None),
        );
        assert!(news(&mut flow, one).is_empty());
        assert_eq!(news(&mut flow, other), if pulled { vec![] } else { vec![Order::Quit] });
        assert_eq!(flow.scene, if pulled { Scene::Pulled } else { Scene::Shelf });
    }
}

#[test]
fn a_drop_before_an_sd_card_is_open_waits_for_it() {
    // Before there is one, while it is asked about, made and opened, and while its games are looked at.
    let mut flow = flow();
    assert!(flow.drop_files(files(&["a.bin"])).is_empty());
    news(&mut flow, News::Drives(vec![drive("A", 1, false)]));
    flow.drop_files(files(&["b.bin"]));
    flow.pick(0);
    flow.drop_files(files(&["c.bin"]));
    flow.erase_it();
    making(&mut flow, Stage::Writing);
    flow.drop_files(files(&["d.bin"]));
    news(&mut flow, News::Made(Ok(drive("A", 9, true).id)));
    assert!(matches!(flow.scene, Scene::Opening { made: true, .. }));
    assert!(flow.drop_files(files(&["e.bin"])).is_empty());
    assert!(news(&mut flow, opened("0.2.0")).is_empty());
    assert!(flow.drop_files(files(&["f.bin"])).is_empty(), "its games are looked at first");
    let all = files(&["a.bin", "b.bin", "c.bin", "d.bin", "e.bin", "f.bin"]);
    assert_eq!(news(&mut flow, News::Scanned(Ok(done(0)))), [Order::Add(all)]);
    // One that is there already is news here, unlike after an SD card came out halfway.
    let there = refused("a.bin", Refused::AlreadyThere { title: "A".into() });
    news(&mut flow, News::Added(AddReport { refused: vec![there], ..Default::default() }, done(5), None));
    assert_eq!(flow.over, Some(Over::LeftOut));
}

#[test]
fn a_drop_during_the_eject_is_for_the_next_sd_card_or_this_one_if_it_stays() {
    for stays in [false, true] {
        let mut flow = on_the_shelf(2);
        assert!(matches!(flow.eject()[..], [Order::Eject(_)]));
        assert!(flow.drop_files(files(&["a.bin"])).is_empty());
        let orders = if stays {
            news(&mut flow, News::Ejected(Err(Problem::Busy)));
            flow.keep()
        } else {
            news(&mut flow, News::Ejected(Ok(())));
            news(&mut flow, News::Drives(vec![]));
            assert!(matches!(news(&mut flow, News::Drives(vec![drive("B", 5, true)]))[..], [Order::Open(_)]));
            news(&mut flow, opened("0.2.0"));
            news(&mut flow, News::Scanned(Ok(done(0))))
        };
        assert_eq!(orders, [Order::Add(files(&["a.bin"]))], "stays: {stays}");
    }
}

#[test]
fn games_on_their_way_are_named_in_order() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin", "b.bin", "c.bin"]));
    let step = |flow: &mut Flow, step| news(flow, News::Adding(step, None));
    step(&mut flow, AddStep::Found(vec!["a".into(), "b".into(), "c".into()]));
    step(&mut flow, AddStep::Reading { file: "a.bin".into(), done: 0, of: 3 });
    assert_eq!(flow.coming(), ["a", "b", "c"]);
    step(&mut flow, AddStep::Copying { title: "Crazy Taxi".into(), done: 0, of: 3, written: 0, total: 9 });
    assert_eq!(flow.coming(), ["Crazy Taxi", "b", "c"]);
    step(&mut flow, AddStep::Reading { file: "c.bin".into(), done: 2, of: 3 });
    assert_eq!(flow.coming(), ["c"]);
    news(&mut flow, News::Added(AddReport { added: vec![added("c")], ..Default::default() }, done(5), None));
    assert!(flow.coming().is_empty());
}

#[test]
fn added_games_are_news_once_and_when_their_art_is_there() {
    let mut flow = on_the_shelf(2);
    assert_eq!(flow.take_added(), None);
    let report = |names: &[&str]| AddReport { added: names.iter().map(|n| added(n)).collect(), ..Default::default() };
    flow.drop_files(files(&["a.bin", "b.bin"]));
    assert_eq!(news(&mut flow, News::Added(report(&["a", "b"]), shelf(4), None)), [Order::Art]);
    assert_eq!(flow.take_added(), None, "the art is still coming");
    // One more, while the art comes.
    assert_eq!(flow.drop_files(files(&["c.bin"])), [Order::Add(files(&["c.bin"]))]);
    assert!(news(&mut flow, News::ArtDone(ArtReport::default(), done(4), None)).is_empty());
    assert_eq!(news(&mut flow, News::Added(report(&["c"]), shelf(5), None)), [Order::Art]);
    assert!(news(&mut flow, News::ArtDone(ArtReport::default(), done(5), None)).is_empty());
    assert_eq!((flow.take_added(), flow.take_added()), (Some(3), None));
    // Nothing new.
    flow.drop_files(files(&["a.bin"]));
    let there = refused("a.bin", Refused::AlreadyThere { title: "A".into() });
    news(&mut flow, News::Added(AddReport { refused: vec![there], ..Default::default() }, done(5), None));
    assert_eq!(flow.take_added(), None);
    // What did not fit is the news.
    flow.drop_files(files(&["d.bin", "e.bin"]));
    let big = refused("e.bin", Refused::TooBig { title: "E".into(), needs: 2, free: 1 });
    let end = AddReport { added: vec![added("d")], refused: vec![big], stopped: None };
    news(&mut flow, News::Added(end, done(6), None));
    assert_eq!(flow.take_added(), None);
}

#[test]
fn an_sd_card_that_comes_back_carries_on() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin", "b.bin"]));
    news(&mut flow, News::Adding(AddStep::Reading { file: "b.bin".into(), done: 1, of: 2 }, None));
    assert_eq!(news(&mut flow, News::Drives(vec![])), [Order::Stop]);
    assert_eq!((&flow.scene, flow.waiting()), (&Scene::Pulled, 1));
    // The work's own last word comes after that, and changes nothing.
    let end = AddReport { stopped: Some(Stopped::Card(CardProblem::Gone)), ..Default::default() };
    assert!(news(&mut flow, News::Added(end, done(2), None)).is_empty());
    assert_eq!((&flow.scene, flow.waiting()), (&Scene::Pulled, 1));
    // Another SD card is not it.
    assert!(news(&mut flow, News::Drives(vec![drive("B", 2, true)])).is_empty());
    let back = drive("A", 3, true);
    assert_eq!(news(&mut flow, News::Drives(vec![back.clone()])), [Order::Open(back)]);
    news(&mut flow, opened("0.2.0"));
    assert_eq!(news(&mut flow, News::Scanned(Ok(done(3)))), [Order::Add(files(&["a.bin", "b.bin"]))]);
    // The first was there already, which is no news to anyone.
    let there = refused("a.bin", Refused::AlreadyThere { title: "A".into() });
    let report = AddReport { added: vec![added("b")], refused: vec![there], stopped: None };
    news(&mut flow, News::Added(report, done(4), None));
    assert!(card_of(&flow).refused.is_empty() && flow.over.is_none());
}

#[test]
fn what_was_on_its_way_can_be_left_out() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin"]));
    news(&mut flow, News::Drives(vec![drive("B", 2, false)]));
    assert_eq!(flow.scene, Scene::Pulled);
    assert!(flow.leave_out().is_empty());
    assert_eq!(flow.scene, Scene::Pick);
    assert!(flow.card.is_none());
}

#[test]
fn ejecting_waits_for_the_art_and_never_cuts_a_copy_short() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin"]));
    assert!(flow.eject().is_empty(), "not while copying");
    let report = AddReport { added: vec![added("a")], ..Default::default() };
    assert_eq!(news(&mut flow, News::Added(report, shelf(3), None)), [Order::Art]);
    assert_eq!(flow.eject(), [Order::Stop]);
    assert_eq!(flow.scene, Scene::Ejecting);
    let id = drive("A", 1, true).id;
    let end = ArtReport { stopped: vec![Stopped::Cancelled], ..Default::default() };
    assert_eq!(news(&mut flow, News::ArtDone(end, shelf(3), None)), [Order::Eject(id)]);
    news(&mut flow, News::Ejected(Ok(())));
    assert_eq!(flow.scene, Scene::SendOff { games: 3 });
    // It is still in the slot. Only when it has been out does it count again.
    news(&mut flow, News::Drives(vec![drive("A", 1, true)]));
    assert_eq!(flow.scene, Scene::SendOff { games: 3 });
    news(&mut flow, News::Drives(vec![]));
    assert_eq!(flow.scene, Scene::SendOff { games: 3 });
    assert_eq!(news(&mut flow, News::Drives(vec![drive("A", 1, true)])).len(), 1);
}

#[test]
fn an_ejected_sd_card_that_is_listed_again_was_not_put_in() {
    let mut flow = on_the_shelf(2);
    assert_eq!(flow.eject().len(), 1);
    news(&mut flow, News::Drives(vec![]));
    news(&mut flow, News::Ejected(Ok(())));
    assert!(news(&mut flow, News::Drives(vec![drive("A", 1, true)])).is_empty());
    assert_eq!(flow.scene, Scene::SendOff { games: 2 });
    assert!(flow.another().is_empty());
    assert_eq!(flow.scene, Scene::PutIn);
    // The same SD card, put in once more.
    assert_eq!(news(&mut flow, News::Drives(vec![drive("A", 2, true)])).len(), 1);
}

#[test]
fn an_eject_that_fails_can_be_tried_again() {
    let mut flow = on_the_shelf(2);
    assert_eq!(flow.eject().len(), 1);
    news(&mut flow, News::Ejected(Err(Problem::InUse)));
    assert!(matches!(flow.scene, Scene::Failed { again: Again::Eject, .. }));
    assert_eq!(flow.again().len(), 1);
    news(&mut flow, News::Ejected(Err(Problem::InUse)));
    flow.keep();
    assert_eq!(flow.scene, Scene::Shelf);
}

#[test]
fn files_that_did_not_fit_are_said_and_the_art_still_comes() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin", "b.bin"]));
    let big = refused("b.bin", Refused::TooBig { title: "B".into(), needs: 2, free: 1 });
    let report = AddReport { added: vec![added("a")], refused: vec![big], stopped: None };
    assert_eq!(news(&mut flow, News::Added(report, shelf(3), None)), [Order::Art]);
    assert_eq!(card_of(&flow).notice, Some(Notice::Full { games: 1 }));
    news(&mut flow, News::ArtDone(ArtReport::default(), done(3), None));
    assert_eq!(card_of(&flow).notice, Some(Notice::Full { games: 1 }));
    flow.notice_key();
    assert_eq!(flow.over, Some(Over::LeftOut));
    flow.close_over();
    assert!(card_of(&flow).refused.is_empty() && card_of(&flow).notice.is_none());
}

#[test]
fn signing_in_is_offered_once_and_brings_the_rest() {
    let mut flow = on_the_shelf(2);
    flow.login = Some(None);
    flow.card.as_mut().unwrap().shelf = shelf(2);
    assert_eq!(flow.carry_on(), [Order::Art]);
    let end = || ArtReport { stopped: vec![Stopped::SignIn], ..Default::default() };
    news(&mut flow, News::ArtDone(end(), shelf(2), None));
    assert_eq!(card_of(&flow).notice, Some(Notice::SignIn));
    flow.notice_key();
    flow.asking();
    news(&mut flow, News::SignedIn(Err(LoginProblem::WrongLogin)));
    assert!(matches!(&flow.over, Some(Over::SignIn { trouble, asking: false }) if !trouble.is_empty()));
    assert_eq!(news(&mut flow, News::SignedIn(Ok("me".into()))), [Order::Art]);
    assert_eq!((&flow.over, &card_of(&flow).notice), (&None, &None));

    news(&mut flow, News::ArtDone(end(), shelf(2), None));
    flow.notice_key();
    flow.close_over();
    flow.drop_files(files(&["a.bin"]));
    let report = AddReport { added: vec![added("a")], ..Default::default() };
    news(&mut flow, News::Added(report, shelf(3), None));
    news(&mut flow, News::ArtDone(end(), shelf(3), None));
    assert_eq!(card_of(&flow).notice, None, "Not now was an answer");
}

#[test]
fn a_build_for_testing_says_so_and_offers_no_sign_in() {
    let mut flow = on_the_shelf(2);
    flow.can_download = false;
    flow.card.as_mut().unwrap().shelf = shelf(2);
    flow.carry_on();
    let end = ArtReport { stopped: vec![Stopped::SignIn], ..Default::default() };
    news(&mut flow, News::ArtDone(end, shelf(2), None));
    assert_eq!(card_of(&flow).notice, Some(Notice::NoArt));
}

#[test]
fn an_older_booty_can_be_updated_and_a_new_one_cannot() {
    let mut flow = on_the_shelf(2);
    assert!(!flow.can_update() && flow.update().is_empty());
    flow.card.as_mut().unwrap().version = Some("0.1.9".into());
    assert_eq!(flow.update(), [Order::Update(file())]);
    news(&mut flow, News::Updated(Ok(())));
    assert_eq!(flow.scene, Scene::Shelf);
    assert!(!flow.can_update());
}

#[test]
fn closing_waits_for_the_work_to_end() {
    let mut flow = on_the_shelf(2);
    flow.drop_files(files(&["a.bin", "b.bin"]));
    assert_eq!(flow.close(), [Order::Stop]);
    let end = AddReport { stopped: Some(Stopped::Cancelled), ..Default::default() };
    assert_eq!(news(&mut flow, News::Added(end, done(2), None)), [Order::Quit]);
    assert_eq!(on_the_shelf(1).close(), [Order::Quit]);
    let mut stuck = on_the_shelf(2);
    stuck.drop_files(files(&["a.bin"]));
    stuck.close();
    assert_eq!(stuck.close(), [Order::Quit], "asked twice, it does not wait");
}

#[test]
fn a_report_finds_the_sd_card_that_is_in() {
    let mut flow = on_the_shelf(2);
    flow.settings();
    let there = PathBuf::from("/run/media/pat/BOOTY GAMES");
    flow.drives[0].volumes.iter_mut().for_each(|v| v.mounted = (v.name == GAMES_VOLUME).then(|| there.clone()));
    assert_eq!(flow.report(), [Order::Report(Some(there))]);
    assert!(flow.report().is_empty(), "one at a time");
    news(&mut flow, News::Reported(Err("full".into())));
    assert_eq!(flow.report, Report::Failed);
    assert_eq!(flow.report().len(), 1, "it can be tried again");
    news(&mut flow, News::Reported(Ok(())));
    assert_eq!(flow.report, Report::Saved);
}

#[test]
fn starting_over_asks_and_can_be_taken_back() {
    let mut flow = on_the_shelf(2);
    flow.settings();
    assert!(flow.start_over().is_empty());
    assert_eq!((&flow.over, &flow.scene), (&None, &Scene::Erase(drive("A", 1, true))));
    flow.escape();
    assert_eq!(flow.scene, Scene::Shelf);
}

/// An SD card was picked and ERASE IT pressed before the newest Booty was known.
fn awaiting() -> (Flow, Drive) {
    let (mut flow, a) = (Flow::new(true, true), drive("A", 1, false));
    news(&mut flow, News::Drives(vec![a.clone()]));
    flow.pick(0);
    assert!(matches!(flow.scene, Scene::Erase(_)));
    assert_eq!(flow.erase_it(), [Order::Look]);
    (flow, a)
}

#[test]
fn an_sd_card_waits_until_the_newest_booty_is_known() {
    let (mut flow, a) = awaiting();
    assert_eq!(news(&mut flow, News::Newest(Ok(newest()))), [Order::Make(a, file())]);
    // One that comes while it is being written changes nothing.
    assert!(news(&mut flow, News::Newest(Ok(too_new()))).is_empty());
    assert!(matches!(flow.scene, Scene::Making { .. }) && !flow.awaited && flow.release == newest());
}

#[test]
fn without_internet_it_says_so_before_anything_is_erased() {
    let (mut flow, _) = awaiting();
    assert!(news(&mut flow, News::Newest(Err(Problem::Offline))).is_empty());
    assert!(matches!(flow.scene, Scene::Failed { failure: Failure::Offline, .. }));
    assert_eq!(flow.again(), [Order::Look]);
    // Stopping needs nobody's answer, and the answer that still comes starts nothing.
    assert!(flow.stop_making().is_empty());
    assert!(!matches!(flow.scene, Scene::Making { .. }));
    assert!(news(&mut flow, News::Newest(Ok(newest()))).is_empty());
    assert!(!matches!(flow.scene, Scene::Making { .. }));
}

#[test]
fn the_window_closes_at_once_while_it_waits() {
    let (mut flow, _) = awaiting();
    assert_eq!(flow.close(), [Order::Quit]);
}

#[test]
fn an_app_that_is_too_old_erases_nothing() {
    let (mut flow, _) = awaiting();
    assert!(news(&mut flow, News::Newest(Ok(too_new()))).is_empty());
    assert!(matches!(flow.scene, Scene::Failed { failure: Failure::OldApp, .. }));
    flow.again();
    flow.pick(0);
    assert!(matches!(flow.scene, Scene::Failed { failure: Failure::OldApp, .. }));
}

#[test]
fn an_older_sd_card_says_that_the_app_is_too_old() {
    let mut flow = on_the_shelf(3);
    assert!(!flow.needs_new_app());
    news(&mut flow, News::Newest(Ok(too_new())));
    assert!(flow.needs_new_app() && !flow.can_update());
    assert!(flow.update().is_empty());
    // Without an answer, what was known stays.
    news(&mut flow, News::Newest(Err(Problem::Offline)));
    assert!(flow.needs_new_app());
}

fn with_new_app() -> Release {
    Release { app: Some(("0.9.0".into(), Some(file()))), ..newest() }
}

#[test]
fn the_app_replaces_itself_and_opens_again() {
    let mut flow = on_the_shelf(3);
    assert!(flow.update_app().is_empty());
    news(&mut flow, News::Newest(Ok(with_new_app())));
    assert_eq!(flow.new_app(), Some("0.9.0"));
    assert_eq!(flow.update_app(), [Order::FetchApp(file())]);
    assert!(flow.update_app().is_empty(), "once is enough");
    news(&mut flow, News::FetchingApp(0.5));
    assert_eq!(flow.renewal, Renewal::Fetching(0.5));
    assert_eq!(news(&mut flow, News::AppFetched(Ok("/new".into()))), [Order::ReplaceApp("/new".into())]);
    assert_eq!(news(&mut flow, News::AppReplaced(Ok(()))), [Order::Reopen, Order::Quit]);
}

#[test]
fn a_new_app_waits_until_the_sd_card_is_written() {
    let (mut flow, a) = awaiting();
    assert_eq!(news(&mut flow, News::Newest(Ok(with_new_app()))), [Order::Make(a, file())]);
    assert_eq!(flow.update_app(), [Order::FetchApp(file())]);
    assert!(news(&mut flow, News::AppFetched(Ok("/new".into()))).is_empty());
    assert_eq!(flow.renewal, Renewal::Fetched("/new".into()));
    let orders = news(&mut flow, News::Made(Err(Problem::BadCard)));
    assert_eq!(orders, [Order::ReplaceApp("/new".into())]);
}

#[test]
fn a_new_app_that_does_not_come_can_be_tried_again() {
    let mut flow = on_the_shelf(3);
    news(&mut flow, News::Newest(Ok(with_new_app())));
    flow.update_app();
    assert!(news(&mut flow, News::AppFetched(Err("offline".into()))).is_empty());
    assert_eq!(flow.renewal, Renewal::Failed("offline".into()));
    assert_eq!(flow.update_app(), [Order::FetchApp(file())]);
}

/// The keys of the games on the shelf, in order.
fn games(flow: &Flow) -> Vec<GameKey> {
    card_of(flow).shelf.games.iter().map(|game| game.key.clone()).collect()
}

/// The shelf after these went, as the outfit would tell it.
fn without(flow: &Flow, gone: &[GameKey], stopped: Option<Stopped>) -> News {
    let mut shelf = card_of(flow).shelf.clone();
    shelf.games.retain(|game| !gone.contains(&game.key));
    News::Removed(RemoveReport { removed: gone.to_vec(), stopped }, shelf, None)
}

#[test]
fn a_game_is_removed_only_after_a_yes() {
    let mut flow = on_the_shelf(3);
    let all = games(&flow);
    assert!(flow.remove().is_empty(), "nothing is picked");
    flow.pick_game(&all[1]);
    assert_eq!((&card_of(&flow).picked[..], flow.picked_bytes()), (&all[1..2], card_of(&flow).shelf.games[1].bytes));
    // Each way to say no.
    flow.pick_game(&all[1]);
    assert!(card_of(&flow).picked.is_empty() && flow.remove().is_empty());
    for no in [Flow::keep, Flow::escape] {
        flow.pick_game(&all[1]);
        assert!(no(&mut flow).is_empty());
        assert!(card_of(&flow).picked.is_empty() && flow.remove().is_empty());
    }
    flow.pick_game(&all[2]);
    flow.pick_game(&all[0]);
    let two = vec![all[2].clone(), all[0].clone()];
    assert_eq!(flow.remove(), [Order::Remove(two.clone())]);
    assert_eq!(card_of(&flow).work, Work::Removing { title: String::new(), done: 0, of: 2 });
    // Nothing else can be begun meanwhile.
    flow.pick_game(&all[1]);
    assert!(card_of(&flow).picked.is_empty() && !flow.can_remove() && !flow.can_start_over());
    assert!(flow.remove().is_empty() && flow.eject().is_empty() && flow.start_over().is_empty());
    let step = Removing { title: "B".into(), done: 1, of: 2 };
    news(&mut flow, News::Removing(step));
    assert_eq!(card_of(&flow).work, Work::Removing { title: "B".into(), done: 1, of: 2 });
    let end = without(&flow, &two, None);
    assert!(news(&mut flow, end).is_empty());
    assert_eq!((games(&flow), &card_of(&flow).work), (vec![all[1].clone()], &Work::Resting));
    assert!(card_of(&flow).going.is_empty() && flow.can_remove());
}

#[test]
fn removing_a_game_stops_the_art_and_then_it_goes_on() {
    let mut flow = on_the_shelf(4);
    let all = games(&flow);
    flow.card.as_mut().unwrap().asked_for_art = false;
    flow.card.as_mut().unwrap().shelf.wanted = shelf(4).wanted;
    assert_eq!(flow.carry_on(), [Order::Art]);
    flow.pick_game(&all[0]);
    assert_eq!(flow.remove(), [Order::Stop]);
    assert_eq!((card_of(&flow).stopping, &card_of(&flow).going[..]), (true, &all[..1]));
    let stopped = ArtReport { stopped: vec![Stopped::Cancelled], ..ArtReport::default() };
    let now = card_of(&flow).shelf.clone();
    assert_eq!(news(&mut flow, News::ArtDone(stopped, now, None)), [Order::Remove(all[..1].to_vec())]);
    // Signing in does not start the art in the middle of it.
    assert!(news(&mut flow, News::SignedIn(Ok("me".into()))).is_empty());
    let end = without(&flow, &all[..1], None);
    assert_eq!(news(&mut flow, end), [Order::Art]);
    assert!(!card_of(&flow).stopping);
}

#[test]
fn games_are_not_removed_while_others_are_copied() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    flow.pick_game(&all[0]);
    assert_eq!(flow.drop_files(files(&["/a.bin"])), [Order::Add(files(&["/a.bin"]))]);
    assert!(card_of(&flow).picked.is_empty(), "a drop is an answer too");
    flow.pick_game(&all[0]);
    assert!(card_of(&flow).picked.is_empty() && flow.remove().is_empty());
}

#[test]
fn what_is_dropped_during_a_removal_is_copied_after_it() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    flow.pick_game(&all[0]);
    flow.remove();
    assert!(flow.drop_files(files(&["/a.bin"])).is_empty());
    let end = without(&flow, &all[..1], None);
    assert_eq!(news(&mut flow, end), [Order::Add(files(&["/a.bin"]))]);
}

#[test]
fn files_that_wait_for_a_removal_that_fails_are_not_forgotten() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    flow.pick_game(&all[0]);
    flow.remove();
    flow.drop_files(files(&["/a.bin"]));
    let end = without(&flow, &[], Some(CardProblem::ReadOnly.into()));
    assert_eq!(news(&mut flow, end), [Order::Add(files(&["/a.bin"]))]);
    // They are still known when the SD card comes out while they are copied.
    assert_eq!((&card_of(&flow).batch[..], card_of(&flow).waiting), (&files(&["/a.bin"])[..], 1));
}

#[test]
fn art_that_had_no_room_comes_once_a_game_is_gone() {
    let mut flow = on_the_shelf(3);
    let all = games(&flow);
    flow.card.as_mut().unwrap().asked_for_art = false;
    flow.card.as_mut().unwrap().shelf.wanted = shelf(3).wanted;
    assert_eq!(flow.carry_on(), [Order::Art]);
    let full = ArtReport { stopped: vec![CardProblem::Full.into()], ..ArtReport::default() };
    let now = card_of(&flow).shelf.clone();
    assert!(news(&mut flow, News::ArtDone(full, now, None)).is_empty());
    flow.pick_game(&all[0]);
    flow.remove();
    let end = without(&flow, &all[..1], None);
    assert_eq!(news(&mut flow, end), [Order::Art]);
}

#[test]
fn a_game_that_will_not_go_is_said_and_stays() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    flow.pick_game(&all[0]);
    flow.remove();
    let end = without(&flow, &[], Some(CardProblem::ReadOnly.into()));
    news(&mut flow, end);
    assert_eq!((games(&flow), &card_of(&flow).work), (all.clone(), &Work::Resting));
    assert_eq!(card_of(&flow).notice, Some(Notice::Other(CardProblem::ReadOnly.to_string())));
    // Another try takes that away.
    flow.pick_game(&all[0]);
    flow.remove();
    assert_eq!(card_of(&flow).notice, None);
}

#[test]
fn an_sd_card_pulled_out_during_a_removal_forgets_it() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    flow.pick_game(&all[0]);
    flow.remove();
    assert_eq!(news(&mut flow, News::Drives(vec![])), [Order::Stop]);
    assert_eq!(flow.scene, Scene::Pulled);
    assert!(card_of(&flow).going.is_empty());
    let late = without(&flow, &[], Some(CardProblem::Gone.into()));
    assert!(news(&mut flow, late).is_empty());
    let back = drive("A", 2, true);
    assert_eq!(news(&mut flow, News::Drives(vec![back.clone()])), [Order::Open(back)]);
    news(&mut flow, opened("0.2.0"));
    assert!(news(&mut flow, News::Scanned(Ok(done(2)))).is_empty(), "it is asked for anew, or not at all");
}

#[test]
fn closing_waits_for_the_removal() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    all.iter().for_each(|key| flow.pick_game(key));
    flow.remove();
    assert_eq!(flow.close(), [Order::Stop]);
    let end = without(&flow, &all[..1], Some(Stopped::Cancelled));
    assert_eq!(news(&mut flow, end), [Order::Quit]);
}

#[test]
fn a_game_removed_right_after_it_was_added_is_no_news() {
    let mut flow = on_the_shelf(2);
    let all = games(&flow);
    flow.card.as_mut().unwrap().added = all.clone();
    flow.pick_game(&all[0]);
    flow.remove();
    assert_eq!(flow.take_added(), None);
    let end = without(&flow, &all[..1], None);
    news(&mut flow, end);
    assert_eq!(flow.take_added(), Some(1));
}
