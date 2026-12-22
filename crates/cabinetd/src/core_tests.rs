//! Every rule in FUNC-SPEC section 5 that needs no network. The tests named like `alive_*`, `checking_*` and
//! `running_*` follow the cases of `tests/test_cabinet.py` in the original.

use super::*;
use booty_netdimm::Version;
use booty_proto::Options;
use std::{cell::RefCell, rc::Rc};

const MB: u64 = 1 << 20;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Inner>>);

#[derive(Default)]
struct Inner {
    saved: Vec<Record>,
    broken_disk: bool,
    problem: Option<Problem>,
    size: u64,
}

impl World for Fake {
    fn save(&mut self, record: &Record) -> io::Result<()> {
        let mut inner = self.0.borrow_mut();
        if inner.broken_disk {
            return Err(io::Error::other("disk full"));
        }
        inner.saved.push(record.clone());
        Ok(())
    }

    fn look(&self, _: &Game) -> Result<u64, Problem> {
        let inner = self.0.borrow();
        inner.problem.clone().map_or(Ok(inner.size), Err)
    }
}

impl Fake {
    fn last(&self) -> Record {
        self.0.borrow().saved.last().unwrap().clone()
    }
}

fn game(title: &str) -> Game {
    Game { id: None, title: title.into(), system: System::Naomi, file: title.into(), options: Options::default() }
}

fn cabinet() -> Cabinet {
    Cabinet {
        name: "New Net City".into(),
        address: "10.77.0.2".into(),
        system: System::Naomi,
        key_chip: true,
        skip_memory_check: false,
        region: Default::default(),
    }
}

fn info(crc: u32, status: CrcStatus) -> Info {
    Info {
        current_game_crc: crc,
        current_game_size: 5555,
        game_crc_status: status,
        memory_size: 512,
        firmware_version: Version::V3_17,
        available_game_memory: 480 * MB,
        control_address: 0,
    }
}

fn at(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn loaded(title: &str, by_request: bool) -> Option<Loaded> {
    Some(Loaded { game: game(title), crc: 7, by_request, in_use_left: 100 })
}

/// A service on a cabinet whose record says `record`. `same_boot`: only the service restarted.
fn start(record: Record, same_boot: bool) -> (Core<Fake>, Fake) {
    let world = Fake::default();
    let record = Record { cabinet: Some(cabinet()), boot: "one".into(), ..record };
    let boot = if same_boot { "one" } else { "two" };
    (Core::new(world.clone(), Timing::default(), record, boot, at(0)), world)
}

/// The same, and the cabinet has answered a ping and then this.
fn start_with(record: Record, same_boot: bool, answer: Option<Info>) -> (Core<Fake>, Fake) {
    let (mut core, world) = start(record, same_boot);
    core.ping(true, at(0));
    answer_look(&mut core, answer, 0);
    (core, world)
}

/// The service asks the cabinet what it holds, now and not earlier, and this is the answer.
fn answer_look(core: &mut Core<Fake>, answer: Option<Info>, now: u64) {
    let todo = core.tick(at(now));
    let [Do::Look(number)] = todo[..] else { panic!("{todo:?}") };
    core.looked(number, answer.as_ref(), at(now));
}

fn empty() -> (Core<Fake>, Fake) {
    start_with(Record::default(), true, Some(info(0, CrcStatus::Invalid)))
}

fn send(core: &mut Core<Fake>, title: &str, now: u64) -> Vec<Do> {
    core.request(1, Request::Send { game: game(title) }, at(now))
}

fn refused(problem: Problem) -> Vec<Do> {
    vec![Do::Tell(1, Event::Refused { problem })]
}

fn is_refused(todo: &[Do]) -> bool {
    matches!(todo, [Do::Tell(1, Event::Refused { .. })])
}

/// Send `title` at `now` and let it arrive.
fn load(core: &mut Core<Fake>, title: &str, crc: u32, now: u64) {
    assert_eq!(send(core, title, now), []);
    assert_eq!(core.tick(at(now + 3)), [Do::StartJob(game(title))]);
    core.touching(at(now + 3));
    core.finished(Outcome::Loaded { crc }, at(now + 3));
}

fn power_cycle(core: &mut Core<Fake>, answer: Info, now: u64) {
    (0..PINGS_TO_BELIEVE).for_each(|_| core.ping(false, at(now)));
    (0..PINGS_TO_BELIEVE).for_each(|_| core.ping(true, at(now)));
    answer_look(core, Some(answer), now);
}

fn title(now: &Now) -> &str {
    match now {
        Now::Starting { game, .. }
        | Now::Preparing { game }
        | Now::Sending { game, .. }
        | Now::Checking { game }
        | Now::Loaded { game, .. }
        | Now::Failed { game, .. } => &game.title,
        Now::NoCabinet => "no cabinet",
        Now::Unreachable { .. } => "unreachable",
        Now::Empty => "empty",
    }
}

#[test]
fn a_send_goes_through_its_steps() {
    let (mut core, world) = empty();
    assert_eq!(core.now(at(0)), Now::Empty);
    assert_eq!(send(&mut core, "a", 10), []);
    assert_eq!(core.now(at(10)), Now::Starting { game: game("a"), replaces: None });
    assert_eq!(core.next_tick(at(10)), at(13));
    assert_eq!(core.tick(at(12)), []);
    assert_eq!(core.tick(at(13)), [Do::StartJob(game("a"))]);
    assert_eq!(core.now(at(13)), Now::Preparing { game: game("a") });
    core.touching(at(14));
    assert!(world.last().interrupted, "a power cut from here on must not leave a wrong claim");
    core.sending(5, 10, 3);
    assert_eq!(core.now(at(15)), Now::Sending { game: game("a"), sent: 5, total: 10, bytes_per_second: 3 });
    core.checking();
    assert_eq!(core.now(at(16)), Now::Checking { game: game("a") });
    core.finished(Outcome::Loaded { crc: 9 }, at(20));
    assert_eq!(core.now(at(20)), Now::Loaded { game: game("a"), may_be_in_use: true });
    let saved = world.last();
    assert_eq!((saved.last_played, saved.interrupted), (Some(game("a")), false));
    assert_eq!(saved.loaded, Some(Loaded { game: game("a"), crc: 9, by_request: true, in_use_left: 1800 }));
}

#[test]
fn canceling_in_the_window_keeps_the_old_game() {
    let (mut core, _) = empty();
    load(&mut core, "a", 9, 0);
    send(&mut core, "b", 10);
    assert_eq!(core.now(at(10)), Now::Starting { game: game("b"), replaces: Some(game("a")) });
    assert_eq!(core.request(1, Request::Cancel, at(11)), []);
    assert_eq!(core.now(at(11)), Now::Loaded { game: game("a"), may_be_in_use: true });
    assert_eq!(core.tick(at(20)), []);
}

#[test]
fn canceling_a_send_leaves_no_game() {
    let (mut core, world) = empty();
    load(&mut core, "a", 9, 0);
    send(&mut core, "b", 10);
    core.tick(at(13));
    core.touching(at(13));
    assert_eq!(core.request(1, Request::Cancel, at(14)), [Do::CancelJob]);
    core.finished(Outcome::Canceled { touched: true }, at(15));
    assert_eq!((core.now(at(15)), world.last().loaded), (Now::Empty, None));
    // While the file was still being prepared, nothing had happened to the old game.
    load(&mut core, "a", 9, 20);
    send(&mut core, "b", 30);
    core.tick(at(33));
    core.finished(Outcome::Canceled { touched: false }, at(34));
    assert_eq!(title(&core.now(at(34))), "a");
    assert!(is_refused(&core.request(1, Request::Cancel, at(35))));
}

#[test]
fn one_send_at_a_time() {
    let (mut core, _) = empty();
    send(&mut core, "a", 0);
    assert_eq!(send(&mut core, "b", 1), refused(Problem::Busy));
    core.tick(at(3));
    assert_eq!(send(&mut core, "b", 4), refused(Problem::Busy));
    assert_eq!(core.request(1, Request::Find, at(4)), refused(Problem::Busy));
    assert_eq!(core.request(1, Request::SetCabinet { cabinet: cabinet() }, at(4)), refused(Problem::Busy));
    assert_eq!(title(&core.now(at(4))), "a");
    // Pings before the send, or lost in it, say nothing.
    (0..9).for_each(|_| core.ping(false, at(5)));
    assert_eq!(title(&core.now(at(5))), "a");
}

#[test]
fn what_cannot_work_is_refused_and_changes_nothing() {
    let (mut core, world) = empty();
    load(&mut core, "a", 9, 0);
    let before = core.state(at(5));
    let wrong = Game { system: System::Naomi2, ..game("b") };
    let todo = core.request(1, Request::Send { game: wrong }, at(5));
    assert_eq!(todo, refused(Problem::WrongSystem { needs: System::Naomi2 }));
    world.0.borrow_mut().size = 481 * MB;
    assert_eq!(send(&mut core, "b", 5), refused(Problem::TooBig { needs: 481 * MB, has: 480 * MB }));
    world.0.borrow_mut().problem = Some(Problem::FileMissing);
    assert_eq!(send(&mut core, "b", 5), refused(Problem::FileMissing));
    assert_eq!(core.state(at(5)), before);
    world.0.borrow_mut().problem = None;
    (0..3).for_each(|_| core.ping(false, at(5)));
    assert_eq!(send(&mut core, "b", 5), refused(Problem::CannotReach));

    let mut none = Core::new(Fake::default(), Timing::default(), Record::default(), "one", at(0));
    assert_eq!(none.now(at(0)), Now::NoCabinet);
    assert_eq!(send(&mut none, "b", 5), refused(Problem::CannotReach));
}

#[test]
fn which_systems_run_what() {
    use System::*;
    let all = [Naomi, Naomi2, Atomiswave, Triforce, Chihiro];
    let list = |cabinet| all.into_iter().filter(|game| runs(cabinet, *game)).collect::<Vec<_>>();
    assert_eq!(list(Naomi), [Naomi, Atomiswave]);
    assert_eq!(list(Naomi2), [Naomi, Naomi2, Atomiswave]);
    assert_eq!((list(Triforce), list(Chihiro)), (vec![Triforce], vec![Chihiro]));
}

#[test]
fn failures_count_tries_of_the_same_game_in_a_row() {
    let (mut core, _) = empty();
    let mut fail = |title: &str, now| {
        send(&mut core, title, now);
        core.tick(at(now + 3));
        core.finished(Outcome::Failed { problem: Problem::ConnectionLost, tries: 2 }, at(now + 3));
        match core.now(at(now + 3)) {
            Now::Failed { failures, .. } => failures,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!([fail("a", 0), fail("a", 10), fail("b", 20), fail("a", 30)], [2, 4, 2, 2]);
    load(&mut core, "a", 9, 40);
    send(&mut core, "a", 50);
    core.tick(at(53));
    core.finished(Outcome::Failed { problem: Problem::FileDamaged, tries: 1 }, at(53));
    assert!(matches!(core.now(at(53)), Now::Failed { failures: 1, .. }));
}

fn still_loaded(core: &Core<Fake>) -> Option<Game> {
    let Now::Failed { still_loaded, .. } = core.now(at(99)) else { panic!("no failure") };
    still_loaded
}

#[test]
fn a_failure_names_the_old_game_only_while_it_is_surely_there() {
    let failed = |touched: bool, problem| {
        let (mut core, _) = empty();
        load(&mut core, "a", 9, 0);
        send(&mut core, "b", 10);
        core.tick(at(13));
        if touched {
            core.touching(at(13));
        }
        core.finished(Outcome::Failed { problem, tries: 1 }, at(14));
        core
    };
    let mut core = failed(false, Problem::FileDamaged);
    assert_eq!(still_loaded(&core), Some(game("a")));
    // One missed ping is not a power cycle, but nobody knows yet; after enough of them it is one.
    (0..PINGS_TO_BELIEVE).for_each(|_| core.ping(false, at(15)));
    assert_eq!(still_loaded(&core), None);
    core.ping(true, at(16));
    assert_eq!(still_loaded(&core), None);

    assert_eq!(still_loaded(&failed(true, Problem::ConnectionLost)), None, "half overwritten");
    assert_eq!(still_loaded(&failed(false, Problem::CannotReach)), None, "off, or only the cable");
    let (mut core, _) = empty();
    send(&mut core, "b", 10);
    core.tick(at(13));
    core.finished(Outcome::Failed { problem: Problem::FileDamaged, tries: 1 }, at(13));
    assert_eq!(still_loaded(&core), None, "there was none");
}

#[test]
fn a_failure_can_be_dismissed_and_the_truth_is_looked_up() {
    // Nothing was sent: the old game is still there.
    let (mut core, _) = empty();
    load(&mut core, "a", 9, 0);
    send(&mut core, "b", 10);
    core.tick(at(13));
    core.finished(Outcome::Failed { problem: Problem::UnlockFailed, tries: 1 }, at(13));
    assert_eq!(still_loaded(&core), Some(game("a")));
    assert_eq!(core.request(1, Request::Cancel, at(14)), []);
    assert_eq!(title(&core.now(at(14))), "a");
    // It stopped somewhere in the middle: ask the cabinet.
    for (crc, expected) in [(9, "a"), (0, "empty")] {
        load(&mut core, "a", 9, 20);
        send(&mut core, "b", 30);
        core.tick(at(33));
        core.touching(at(33));
        core.finished(Outcome::Failed { problem: Problem::ConnectionLost, tries: 2 }, at(34));
        assert_eq!(core.request(1, Request::Cancel, at(35)), []);
        answer_look(&mut core, Some(info(crc, CrcStatus::Valid)), 36);
        assert_eq!(title(&core.now(at(36))), expected);
    }
}

#[test]
fn a_game_that_will_not_give_way_is_followed_after_a_power_cycle() {
    let (mut core, world) = empty();
    send(&mut core, "a", 0);
    core.tick(at(3));
    core.touching(at(3));
    core.finished(Outcome::Failed { problem: Problem::NeedsPowerCycle, tries: 2 }, at(40));
    assert_eq!(world.last().resume, Some(game("a")));
    // The door's own power may come from the cabinet, so this must also work after a restart.
    let saved = world.last();
    power_cycle(&mut core, info(0, CrcStatus::Invalid), 60);
    assert_eq!(title(&core.now(at(60))), "a");
    assert_eq!(core.tick(at(63)), [Do::StartJob(game("a"))]);
    core.finished(Outcome::Loaded { crc: 5 }, at(90));
    assert_eq!(world.last().resume, None);
    assert!(world.last().loaded.unwrap().by_request);

    let (core, _) = start_with(saved.clone(), false, Some(info(0, CrcStatus::Invalid)));
    assert!(matches!(core.now(at(0)), Now::Starting { .. }));
    let (mut core, world) = start(saved, true);
    core.phase = Phase::Failed { game: game("a"), problem: Problem::NeedsPowerCycle };
    core.request(1, Request::Cancel, at(1));
    assert_eq!(world.last().resume, None);
}

#[test]
fn in_use_ends_by_time_and_survives_a_restart() {
    let (mut core, world) = empty();
    load(&mut core, "a", 9, 0);
    let in_use = |core: &Core<Fake>, now| matches!(core.now(at(now)), Now::Loaded { may_be_in_use: true, .. });
    assert!(in_use(&core, 1802) && !in_use(&core, 1803));
    // The time left is saved every minute, so a power cut costs at most that.
    assert_eq!(core.next_tick(at(3)), at(63));
    core.tick(at(63));
    assert_eq!(world.last().loaded.unwrap().in_use_left, 1740);
    let (mut again, _) = start_with(world.last(), true, Some(info(9, CrcStatus::Valid)));
    assert!(in_use(&again, 1739) && !in_use(&again, 1740));
    core.tick(at(1803));
    assert_eq!(world.last().loaded.unwrap().in_use_left, 0);
    assert_eq!(again.next_tick(at(1739)), at(60));
    assert_eq!(again.tick(at(1740)), []);
    assert!(!in_use(&again, 1740));
    // Nothing is left to wait for.
    assert_eq!(again.next_tick(at(1740)), at(1800));
}

#[test]
fn alive_no_game_and_nothing_chosen() {
    let (core, _) = start_with(Record::default(), false, Some(info(0, CrcStatus::Invalid)));
    assert_eq!(core.now(at(0)), Now::Empty);
}

#[test]
fn dead_stays_unreachable() {
    let (mut core, _) = start(Record { loaded: loaded("a", true), ..Default::default() }, true);
    (0..5).for_each(|_| core.ping(false, at(0)));
    assert_eq!(core.now(at(0)), Now::Unreachable { last: Some(game("a")) });
}

#[test]
fn power_on_loads_what_was_chosen() {
    let chosen = PowerOn::Game { game: game("b") };
    let record = Record { power_on: chosen, last_played: Some(game("c")), ..Default::default() };
    // `alive_different_crc` and `alive_bad_crc`: whatever is there is not the chosen game.
    for answer in [info(0, CrcStatus::Invalid), info(123, CrcStatus::Valid), info(7, CrcStatus::Invalid)] {
        let (mut core, _) = start_with(record.clone(), false, Some(answer));
        assert_eq!(title(&core.now(at(0))), "b");
        assert_eq!(core.tick(at(3)), [Do::StartJob(game("b"))]);
        core.finished(Outcome::Loaded { crc: 8 }, at(3));
        assert!(!core.record.loaded.unwrap().by_request);
    }
    let last = Record { power_on: PowerOn::LastPlayed, ..record.clone() };
    let (core, _) = start_with(last, false, Some(info(0, CrcStatus::Invalid)));
    assert_eq!(title(&core.now(at(0))), "c");
    // The service alone restarted. The cabinet was not switched on, so nothing is loaded.
    let (core, _) = start_with(record, true, Some(info(0, CrcStatus::Invalid)));
    assert_eq!(core.now(at(0)), Now::Empty);
}

#[test]
fn power_on_never_replaces_a_requested_game() {
    let power_on = PowerOn::Game { game: game("b") };
    for (by_request, expected) in [(true, "a"), (false, "b")] {
        let record = Record { power_on: power_on.clone(), loaded: loaded("a", by_request), ..Default::default() };
        // `alive_already_running`
        let (core, _) = start_with(record.clone(), false, Some(info(7, CrcStatus::Valid)));
        assert_eq!(title(&core.now(at(0))), expected);
        // With only the service restarted, not even a game from power-on loading is replaced.
        let (core, _) = start_with(record, true, Some(info(7, CrcStatus::Valid)));
        assert_eq!(title(&core.now(at(0))), "a");
    }
}

#[test]
fn power_on_waits_for_the_next_time_after_a_cancel_or_a_failure() {
    let record = Record { power_on: PowerOn::Game { game: game("b") }, ..Default::default() };
    let (mut core, _) = start_with(record, false, Some(info(0, CrcStatus::Invalid)));
    core.request(1, Request::Cancel, at(1));
    assert_eq!((core.now(at(1)), core.tick(at(9))), (Now::Empty, vec![]));
    power_cycle(&mut core, info(0, CrcStatus::Invalid), 20);
    core.tick(at(23));
    core.finished(Outcome::Failed { problem: Problem::ConnectionLost, tries: 2 }, at(30));
    core.ping(true, at(31));
    assert_eq!(core.tick(at(99)), []);
    power_cycle(&mut core, info(0, CrcStatus::Invalid), 100);
    assert!(matches!(core.now(at(100)), Now::Starting { .. }));
}

#[test]
fn power_on_says_what_is_wrong() {
    let record = Record { power_on: PowerOn::Game { game: game("b") }, ..Default::default() };
    let (mut core, world) = start(record, false);
    world.0.borrow_mut().problem = Some(Problem::FileMissing);
    core.ping(true, at(0));
    answer_look(&mut core, Some(info(0, CrcStatus::Invalid)), 0);
    let expected = Now::Failed { game: game("b"), problem: Problem::FileMissing, failures: 1, still_loaded: None };
    assert_eq!(core.now(at(0)), expected);
}

#[test]
fn a_game_kept_by_the_battery_without_a_check_is_sent_again() {
    // `checking_crc_disabled`
    let record = Record { loaded: loaded("a", true), last_played: Some(game("a")), ..Default::default() };
    let disabled = info(7, CrcStatus::Disabled);
    let (core, _) = start_with(record.clone(), false, Some(disabled.clone()));
    assert_eq!(title(&core.now(at(0))), "a");
    assert!(matches!(core.now(at(0)), Now::Loaded { .. }));
    let record = Record { power_on: PowerOn::LastPlayed, ..record };
    let (core, _) = start_with(record.clone(), false, Some(disabled.clone()));
    assert!(matches!(core.now(at(0)), Now::Starting { .. }));
    let (core, _) = start_with(record, true, Some(disabled));
    assert!(matches!(core.now(at(0)), Now::Loaded { .. }));
}

#[test]
fn checking_after_power_on_is_followed_to_its_end() {
    // `alive_already_checking`, `checking_crc_running`, `checking_crc_valid` and `checking_crc_invalid`
    for (end, expected) in [(CrcStatus::Valid, "a"), (CrcStatus::Invalid, "empty"), (CrcStatus::BadMemory, "empty")] {
        let (mut core, _) = start(Record { loaded: loaded("a", true), ..Default::default() }, false);
        core.ping(true, at(0));
        for second in 0..3 {
            answer_look(&mut core, Some(info(7, CrcStatus::Checking)), second);
            assert_eq!(core.now(at(second)), Now::Checking { game: game("a") });
            assert_eq!(core.next_tick(at(second)), at(second + 1));
        }
        answer_look(&mut core, Some(info(7, end)), 3);
        assert_eq!(title(&core.now(at(3))), expected);
    }
}

#[test]
fn running_until_three_pings_are_lost() {
    let (mut core, _) = empty();
    load(&mut core, "a", 9, 0);
    for answered in [true, false, false, true, false, false] {
        // Only pings: no look, no question.
        core.ping(answered, at(5));
        assert_eq!(core.tick(at(5)), []);
        assert_eq!(title(&core.now(at(5))), "a");
    }
    core.ping(false, at(5));
    assert_eq!(core.now(at(5)), Now::Unreachable { last: Some(game("a")) });
}

#[test]
fn no_answer_to_questions() {
    // After a restart of the service, its own record is good enough.
    let record = Record { loaded: loaded("a", true), ..Default::default() };
    let (core, _) = start_with(record.clone(), true, None);
    assert_eq!(title(&core.now(at(0))), "a");
    // After a power cycle or a broken send it is not. Ask again, ever more rarely.
    for record in [record.clone(), Record { interrupted: true, ..record }] {
        // Nobody has played for a while, so only the questions are waited for.
        let record = Record { loaded: loaded("a", true).map(|l| Loaded { in_use_left: 0, ..l }), ..record };
        let (mut core, _) = start(record, false);
        core.tick(at(0));
        core.ping(true, at(0));
        let mut now = 0;
        for wait in [1, 2, 4, 8, 16, 32, 64, 64, 64] {
            answer_look(&mut core, None, now);
            assert_eq!(title(&core.now(at(now))), "unreachable");
            now += wait;
            assert_eq!(core.next_tick(at(now - 1)).max(at(now - 1)), at(now), "{wait}");
        }
        // Switched off and on again, it is asked at once.
        power_cycle(&mut core, info(0, CrcStatus::Invalid), now - 60);
        assert_eq!(core.now(at(now)), Now::Empty);
    }
}

#[test]
fn a_new_address_forgets_the_old_cabinet() {
    let (mut core, world) = empty();
    load(&mut core, "a", 9, 0);
    let mut renamed = Cabinet { name: "Den".into(), ..cabinet() };
    assert_eq!(core.request(1, Request::SetCabinet { cabinet: renamed.clone() }, at(5)), []);
    assert_eq!(title(&core.now(at(5))), "a");
    renamed.address = "10.77.0.3".into();
    core.request(1, Request::SetCabinet { cabinet: renamed }, at(5));
    assert_eq!((core.now(at(5)), world.last().loaded), (Now::Unreachable { last: None }, None));
    // Setting it up is not switching it on.
    core.request(1, Request::SetPowerOn { power_on: PowerOn::LastPlayed }, at(5));
    core.ping(true, at(6));
    answer_look(&mut core, Some(info(0, CrcStatus::Invalid)), 6);
    assert_eq!(core.now(at(6)), Now::Empty);
}

#[test]
fn only_local_addresses() {
    let (mut core, _) = empty();
    for address in ["8.8.8.8", "example.com", "", "10.77.0.2:80", "0.0.0.0", "255.255.255.255", "::1", "224.0.0.1"] {
        let cabinet = Cabinet { address: address.into(), ..cabinet() };
        assert!(is_refused(&core.request(1, Request::SetCabinet { cabinet }, at(0))), "{address}");
    }
    let saved = Record { cabinet: Some(Cabinet { address: "8.8.8.8".into(), ..cabinet() }), ..Default::default() };
    let core = Core::new(Fake::default(), Timing::default(), saved, "one", at(0));
    assert_eq!(core.now(at(0)), Now::NoCabinet);
}

#[test]
fn a_change_that_cannot_be_saved_is_refused() {
    let (mut core, world) = empty();
    let before = core.state(at(0));
    world.0.borrow_mut().broken_disk = true;
    assert!(is_refused(&core.request(1, Request::SetPowerOn { power_on: PowerOn::LastPlayed }, at(0))));
    let cabinet = Cabinet { address: "10.77.0.3".into(), ..cabinet() };
    assert!(is_refused(&core.request(1, Request::SetCabinet { cabinet }, at(0))));
    assert_eq!(core.state(at(0)), before);
    let game = Game { system: System::Chihiro, ..game("b") };
    let todo = core.request(1, Request::SetPowerOn { power_on: PowerOn::Game { game } }, at(0));
    assert_eq!(todo, refused(Problem::WrongSystem { needs: System::Chihiro }));
}

#[test]
fn one_search_answers_everyone_and_spares_the_running_game() {
    let (mut core, _) = empty();
    let known = Some(Ipv4Addr::new(10, 77, 0, 2));
    assert_eq!(core.request(1, Request::Find, at(0)), [Do::Find(known)]);
    assert_eq!(core.request(2, Request::Find, at(0)), []);
    let found = Event::Found { addresses: vec!["10.77.0.2".into()] };
    assert_eq!(core.found(&["10.77.0.2".into()]), [Do::Tell(1, found.clone()), Do::Tell(2, found)]);
    (0..3).for_each(|_| core.ping(false, at(5)));
    assert_eq!(core.request(1, Request::Find, at(0)), [Do::Find(None)]);
}

#[test]
fn questions_never_get_in_the_way_of_a_send() {
    let (mut core, _) = start(Record { loaded: loaded("old", true), ..Default::default() }, false);
    core.ping(true, at(0));
    let [Do::Look(first)] = core.tick(at(0))[..] else { panic!() };
    // Sent while the cabinet has not said yet what it holds.
    assert_eq!(send(&mut core, "a", 0), []);
    core.looked(first, Some(&info(7, CrcStatus::Valid)), at(1));
    assert_eq!(core.tick(at(2)), []);
    core.request(1, Request::Cancel, at(2));
    assert_eq!(title(&core.now(at(2))), "unreachable");
    answer_look(&mut core, Some(info(7, CrcStatus::Valid)), 2);
    assert_eq!(title(&core.now(at(2))), "old");
    // An answer that comes twice, or late, is not used.
    core.looked(first, Some(&info(0, CrcStatus::Invalid)), at(3));
    assert_eq!(title(&core.now(at(3))), "old");
}

#[test]
fn a_record_from_before_regions_still_loads() {
    let mut old = serde_json::to_value(Record { cabinet: Some(cabinet()), ..Default::default() }).unwrap();
    old["cabinet"].as_object_mut().unwrap().remove("region").unwrap();
    let record: Record = serde_json::from_value(old).unwrap();
    assert_eq!(record.cabinet, Some(cabinet()));
}
