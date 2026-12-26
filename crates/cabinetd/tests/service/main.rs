//! The whole service, over its real socket, with a pretend cabinet at the other end of a real connection.

mod real_games;

use booty_cabinetd::{
    Config, Service, Timing,
    ping::Ping,
    prepare::{GameFiles, Image, Prepare},
};
use booty_netdimm::pretend::{Behavior, Cabinet};
use booty_proto::{
    self as proto, Event, FailedOption, Game, Now, Options, PowerOn, Problem, Region, Request, State, System, to_line,
};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    net::Ipv4Addr,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const LONG: Duration = Duration::from_secs(20);

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

struct PowerSwitch(Arc<Cabinet>);

impl Ping for PowerSwitch {
    fn ping(&self, address: Ipv4Addr) -> io::Result<bool> {
        assert_eq!(address, Ipv4Addr::LOCALHOST);
        Ok(self.0.is_on())
    }
}

/// Asking for an unlock makes preparing take until it is canceled.
struct SlowUnlock;

impl Prepare for SlowUnlock {
    fn look(&self, game: &Game) -> Result<u64, Problem> {
        GameFiles.look(game)
    }

    fn prepare(
        &self,
        game: &Game,
        cabinet: &proto::Cabinet,
        canceled: &Arc<AtomicBool>,
    ) -> Result<Box<dyn Image>, Problem> {
        while game.options.unlock && !canceled.load(Ordering::Relaxed) {
            thread::sleep(ms(5));
        }
        GameFiles.prepare(game, cabinet, canceled)
    }
}

struct Setup {
    folder: PathBuf,
    cabinet: Arc<Cabinet>,
    service: Option<Service>,
    boot: u32,
    timing: Timing,
    prepare: Arc<dyn Prepare>,
    look_inside: bool,
}

impl Setup {
    /// A service that already knows its cabinet.
    fn new(behavior: Behavior) -> Self {
        let setup = Setup::bare(behavior);
        let mut door = setup.door();
        door.ask(Request::SetCabinet { cabinet: known_cabinet() });
        door.until(|now| *now == Now::Empty);
        setup
    }

    fn bare(behavior: Behavior) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("booty-cabinetd-{}-{number}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let timing = Timing {
            start_window: ms(150),
            ping_every: ms(15),
            reset_timer_every: ms(40),
            report_every: ms(5),
            retry_pause: ms(20),
            comeback_limit: ms(500),
            question_limit: ms(1500),
            check_every: ms(15),
            check_silence: Duration::from_secs(3),
            restart_limit: Duration::from_secs(3),
            look_inside_after: vec![ms(20), ms(20)],
            // Only the test about it waits for that.
            look_at_bios_after: Duration::from_secs(600),
            ..Timing::default()
        };
        let cabinet = Arc::new(Cabinet::start("127.0.0.1:0", behavior).unwrap());
        let mut setup = Setup {
            folder,
            cabinet,
            service: None,
            boot: 0,
            timing,
            prepare: Arc::new(SlowUnlock),
            look_inside: false,
        };
        setup.start();
        setup
    }

    fn start(&mut self) {
        self.service = None;
        let config = Config {
            socket: self.folder.join("sock"),
            data: self.folder.clone(),
            network: "127.0.0.1/32".parse().unwrap(),
            port: self.cabinet.address().port(),
            send_timeout: Some(1),
            boot: self.boot.to_string(),
            timing: self.timing.clone(),
            prepare: self.prepare.clone(),
            ping: Arc::new(PowerSwitch(self.cabinet.clone())),
            look_inside: self.look_inside,
        };
        self.service = Some(Service::start(config).unwrap());
    }

    fn door(&self) -> Door {
        let stream = UnixStream::connect(self.folder.join("sock")).unwrap();
        stream.set_read_timeout(Some(LONG)).unwrap();
        Door { lines: BufReader::new(stream.try_clone().unwrap()), stream }
    }

    fn game(&self, title: &str, size: usize) -> Game {
        let file = self.folder.join(title);
        let seed = title.len() + usize::from(title.as_bytes()[0]);
        fs::write(&file, (0..size).map(|n| (n * seed % 251) as u8).collect::<Vec<_>>()).unwrap();
        Game { id: None, title: title.into(), system: System::Naomi, file, options: Options::default() }
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.service = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn known_cabinet() -> proto::Cabinet {
    proto::Cabinet {
        name: "Test".into(),
        address: "127.0.0.1".into(),
        system: System::Naomi,
        key_chip: true,
        skip_memory_check: false,
        region: Default::default(),
    }
}

struct Door {
    lines: BufReader<UnixStream>,
    stream: UnixStream,
}

impl Door {
    fn ask(&mut self, request: Request) {
        self.stream.write_all(to_line(&request).unwrap().as_bytes()).unwrap();
    }

    fn next(&mut self) -> Event {
        let mut line = String::new();
        self.lines.read_line(&mut line).expect("the service said nothing for too long");
        serde_json::from_str(&line).unwrap()
    }

    fn state(&mut self) -> State {
        loop {
            if let Event::State { state } = self.next() {
                return *state;
            }
        }
    }

    fn refusal(&mut self) -> Problem {
        loop {
            if let Event::Refused { problem } = self.next() {
                return problem;
            }
        }
    }

    /// Every state up to the first that fits.
    fn until(&mut self, fits: impl Fn(&Now) -> bool) -> Vec<Now> {
        let (mut seen, start) = (Vec::new(), Instant::now());
        loop {
            let now = self.state().now;
            seen.push(now.clone());
            if fits(&now) {
                return seen;
            }
            assert!(start.elapsed() < LONG, "never came: {seen:#?}");
        }
    }

    fn send(&mut self, game: &Game) {
        self.ask(Request::Send { game: game.clone() });
    }
}

fn is_loaded(now: &Now) -> bool {
    matches!(now, Now::Loaded { .. })
}

fn is_failed(now: &Now) -> bool {
    matches!(now, Now::Failed { .. })
}

fn is_sending(now: &Now) -> bool {
    matches!(now, Now::Sending { .. })
}

/// The states came in this order and ended with the last one. A client that is slow to read may miss some.
fn in_order(seen: &[Now], expected: &[&str]) -> bool {
    let mut left = expected.iter();
    let names = seen.iter().map(|now| match now {
        Now::NoCabinet => "no cabinet",
        Now::Unreachable { .. } => "unreachable",
        Now::Empty => "empty",
        Now::Starting { .. } => "starting",
        Now::Preparing { .. } => "preparing",
        Now::Sending { .. } => "sending",
        Now::Checking { .. } => "checking",
        Now::Loaded { .. } => "loaded",
        Now::Failed { .. } => "failed",
    });
    let mut names: Vec<_> = names.collect();
    names.dedup();
    names.iter().all(|name| left.any(|next| next == name)) && names.last() == expected.last()
}

/// How often the cabinet got a packet of this kind.
fn count(setup: &Setup, kind: u8) -> usize {
    setup.cabinet.seen().iter().filter(|seen| seen.kind == kind).count()
}

const RESTART_FOR_SEND: u8 = 0x07;
const UPLOAD: u8 = 0x04;

#[test]
fn from_nothing_to_a_loaded_game() {
    let setup = Setup::bare(Behavior { check_time: ms(60), speed: Some(20_000_000), ..Default::default() });
    let mut door = setup.door();
    assert_eq!(door.state().now, Now::NoCabinet);
    door.ask(Request::Find);
    assert_eq!(door.next(), Event::Found { addresses: vec!["127.0.0.1".into()] });
    door.ask(Request::SetCabinet { cabinet: known_cabinet() });
    assert!(in_order(&door.until(|now| *now == Now::Empty), &["unreachable", "empty"]));

    let game = setup.game("a", 12_000_000);
    door.send(&game);
    let seen = door.until(is_loaded);
    assert!(in_order(&seen, &["starting", "preparing", "sending", "checking", "loaded"]), "{seen:?}");
    let progress: Vec<_> =
        seen.iter().filter_map(|now| if let Now::Sending { sent, .. } = now { Some(*sent) } else { None }).collect();
    let halfway = progress.iter().filter(|sent| (1..12_000_000).contains(*sent)).count();
    assert!(progress.is_sorted() && halfway > 3, "{progress:?}");
    assert_eq!(seen.last(), Some(&Now::Loaded { game, may_be_in_use: true }));
    let held = setup.cabinet.game().unwrap();
    assert!(held.running && held.size == 12_000_000);

    // While it runs: pings, and nothing else until the look at the BIOS.
    let before = setup.cabinet.seen().len();
    thread::sleep(ms(200));
    assert_eq!(setup.cabinet.seen().len(), before);
    door.ask(Request::Find);
    assert_eq!(door.next(), Event::Found { addresses: vec!["127.0.0.1".into()] });
    assert_eq!(setup.cabinet.seen().len(), before);
}

#[test]
fn skipping_the_memory_check() {
    let setup = Setup::new(Behavior { check_time: LONG, ..Default::default() });
    let mut door = setup.door();
    door.ask(Request::SetCabinet { cabinet: proto::Cabinet { skip_memory_check: true, ..known_cabinet() } });
    door.send(&setup.game("a", 50_000));
    door.until(is_loaded);
    let start = Instant::now();
    while !setup.cabinet.game().is_some_and(|game| game.running) {
        assert!(start.elapsed() < LONG);
        thread::sleep(ms(5));
    }
}

#[test]
fn one_retry_then_failed() {
    let setup = Setup::new(Behavior { break_after: 100_000, breaks: 1, ..Default::default() });
    let mut door = setup.door();
    let game = setup.game("a", 8_000_000);
    door.send(&game);
    door.until(is_loaded);
    assert_eq!(count(&setup, RESTART_FOR_SEND), 2);

    setup.cabinet.change(|b| b.breaks = 2);
    door.send(&game);
    let failed = Now::Failed { game: game.clone(), problem: Problem::ConnectionLost, failures: 2, still_loaded: None };
    assert_eq!(door.until(is_failed).last(), Some(&failed));
    assert_eq!(setup.cabinet.game(), None);
    // Asking again works, and dismissing shows that nothing is left.
    door.ask(Request::Cancel);
    door.until(|now| *now == Now::Empty);
}

#[test]
fn a_failed_memory_check_is_sent_again_once() {
    let setup = Setup::new(Behavior { bad_checks: 1, ..Default::default() });
    let mut door = setup.door();
    let game = setup.game("a", 50_000);
    door.send(&game);
    door.until(is_loaded);
    assert_eq!(count(&setup, RESTART_FOR_SEND), 2);
    setup.cabinet.change(|b| b.bad_checks = 2);
    door.send(&game);
    let seen = door.until(is_failed);
    assert_eq!(
        seen.last(),
        Some(&Now::Failed { game, problem: Problem::MemoryCheckFailed, failures: 2, still_loaded: None })
    );
}

#[test]
fn cancel_at_every_stage() {
    let setup = Setup::new(Behavior::default());
    let mut door = setup.door();
    let old = setup.game("old", 50_000);
    door.send(&old);
    door.until(is_loaded);

    let new = setup.game("new", 30_000_000);
    door.send(&new);
    door.until(|now| matches!(now, Now::Starting { .. }));
    door.ask(Request::Cancel);
    assert!(matches!(door.state().now, Now::Loaded { game, .. } if game == old));

    let slow = Game { options: Options { unlock: true, ..Default::default() }, ..new.clone() };
    door.send(&slow);
    door.until(|now| matches!(now, Now::Preparing { .. }));
    door.ask(Request::Cancel);
    assert!(matches!(door.state().now, Now::Loaded { game, .. } if game == old));
    assert!(setup.cabinet.game().unwrap().running);

    setup.cabinet.change(|b| b.speed = Some(20_000_000));
    door.send(&new);
    door.until(|now| matches!(now, Now::Sending { sent, .. } if *sent > 0));
    door.ask(Request::Cancel);
    door.until(|now| *now == Now::Empty);
    assert_eq!(setup.cabinet.game(), None);

    setup.cabinet.change(|b| (b.speed, b.check_time) = (None, LONG));
    door.send(&old);
    door.until(|now| matches!(now, Now::Checking { .. }));
    door.ask(Request::Cancel);
    door.until(|now| *now == Now::Empty);
    let start = Instant::now();
    while setup.cabinet.game().is_some() {
        assert!(start.elapsed() < LONG);
        thread::sleep(ms(5));
    }
}

#[test]
fn a_stubborn_game_needs_a_power_cycle_and_then_goes_on_by_itself() {
    let setup = Setup::new(Behavior::default());
    let mut door = setup.door();
    door.send(&setup.game("old", 50_000));
    door.until(is_loaded);
    setup.cabinet.change(|b| b.stubborn = true);
    let new = setup.game("new", 60_000);
    door.send(&new);
    let failed = Now::Failed { game: new.clone(), problem: Problem::NeedsPowerCycle, failures: 2, still_loaded: None };
    assert_eq!(door.until(is_failed).last(), Some(&failed));
    assert!(setup.cabinet.game().unwrap().running, "the old game goes on");
    setup.cabinet.power(false);
    thread::sleep(ms(150));
    setup.cabinet.power(true);
    door.until(|now| matches!(now, Now::Loaded { game, .. } if *game == new));
}

#[test]
fn power_on_loading_and_the_state_survive_power_cuts() {
    let mut setup = Setup::new(Behavior::default());
    let (chosen, asked) = (setup.game("chosen", 40_000), setup.game("asked", 50_000));
    let mut door = setup.door();
    door.ask(Request::SetPowerOn { power_on: PowerOn::Game { game: chosen.clone() } });
    door.send(&asked);
    door.until(is_loaded);

    // Only the service restarts: the game goes on.
    setup.start();
    let mut door = setup.door();
    let seen = door.until(is_loaded);
    assert!(in_order(&seen, &["unreachable", "loaded"]), "{seen:?}");
    assert_eq!(seen.last(), Some(&Now::Loaded { game: asked.clone(), may_be_in_use: true }));

    // Everything goes off and on, without a battery in the NetDIMM.
    setup.service = None;
    setup.cabinet.power(false);
    setup.boot += 1;
    setup.cabinet.power(true);
    setup.start();
    let mut door = setup.door();
    let state = door.state();
    assert_eq!((state.cabinet, state.power_on), (Some(known_cabinet()), PowerOn::Game { game: chosen.clone() }));
    door.until(|now| matches!(now, Now::Loaded { game, .. } if *game == chosen));

    // With one, the game that was asked for stays.
    door.send(&asked);
    door.until(|now| matches!(now, Now::Loaded { game, .. } if *game == asked));
    setup.cabinet.change(|b| b.battery = true);
    setup.cabinet.power(false);
    door.until(|now| matches!(now, Now::Unreachable { last: Some(game) } if *game == asked));
    let before = count(&setup, UPLOAD);
    setup.cabinet.power(true);
    door.until(|now| matches!(now, Now::Loaded { game, .. } if *game == asked));
    assert_eq!(count(&setup, UPLOAD), before);
}

/// The number of the packet that reads the memory of the cabinet.
const PEEK: u8 = 0x10;

#[test]
fn a_running_game_is_asked_for_the_bios_and_in_a_test_for_more() {
    for look_inside in [false, true] {
        let mut setup = Setup::new(Behavior::default());
        setup.look_inside = look_inside;
        setup.timing.look_at_bios_after = ms(20);
        setup.start();
        let mut door = setup.door();
        let game = Game { id: Some(146), ..setup.game("a", 5000) };
        door.send(&game);
        door.until(|now| matches!(now, Now::Loaded { .. }));
        // The BIOS's version and ending for everyone, and in a test two looks at four values.
        let expected = 14 + if look_inside { 8 } else { 0 };
        let start = std::time::Instant::now();
        while count(&setup, PEEK) < expected && start.elapsed() < LONG {
            std::thread::sleep(ms(10));
        }
        std::thread::sleep(ms(150));
        assert_eq!(count(&setup, PEEK), expected);
        // And the next game loads as ever.
        let next = setup.game("b", 5000);
        door.send(&next);
        door.until(|now| matches!(now, Now::Loaded { game, .. } if *game == next));
    }
}

#[test]
fn a_service_that_dies_in_a_send_claims_nothing_afterwards() {
    let mut setup = Setup::new(Behavior::default());
    let mut door = setup.door();
    door.send(&setup.game("old", 50_000));
    door.until(is_loaded);
    setup.cabinet.change(|b| b.speed = Some(10_000_000));
    door.send(&setup.game("new", 30_000_000));
    door.until(|now| matches!(now, Now::Sending { sent, .. } if *sent > 0));
    // What a power cut would leave on disk at this moment.
    let saved = fs::read(setup.folder.join("cabinet.json")).unwrap();
    setup.service = None;
    fs::write(setup.folder.join("cabinet.json"), saved).unwrap();
    setup.cabinet.change(|b| b.speed = None);
    setup.start();
    let seen = setup.door().until(|now| *now == Now::Empty);
    assert!(seen.iter().all(|now| matches!(now, Now::Empty | Now::Unreachable { last: None })), "{seen:?}");
}

#[test]
fn a_damaged_record_is_set_aside() {
    let mut setup = Setup::new(Behavior::default());
    setup.service = None;
    fs::write(setup.folder.join("cabinet.json"), b"{\"cabinet\": {\"na").unwrap();
    setup.start();
    assert_eq!(setup.door().state().now, Now::NoCabinet);
    assert!(setup.folder.join("cabinet.damaged").exists());
}

#[test]
fn without_a_key_chip_the_timer_is_kept_going() {
    let setup = Setup::new(Behavior { stops_after: Some(ms(600)), ..Default::default() });
    let mut door = setup.door();
    door.ask(Request::SetCabinet { cabinet: proto::Cabinet { key_chip: false, ..known_cabinet() } });
    door.send(&setup.game("a", 50_000));
    door.until(is_loaded);
    // Not even without any door connected.
    drop(door);
    thread::sleep(ms(1500));
    assert!(setup.cabinet.game().unwrap().running);
    let mut door = setup.door();
    door.ask(Request::SetCabinet { cabinet: known_cabinet() });
    thread::sleep(ms(900));
    assert!(!setup.cabinet.game().unwrap().running, "the pretend cabinet does stop without it");
}

#[test]
fn bad_clients_harm_only_themselves() {
    let setup = Setup::new(Behavior { speed: Some(20_000_000), ..Default::default() });
    let mut door = setup.door();
    let mut others = Vec::new();
    // Sends a flood of requests and never reads an answer.
    let mut flood = setup.door();
    others.push(thread::spawn(move || {
        let line = to_line(&Request::SetPowerOn { power_on: PowerOn::Nothing }).unwrap() + "nonsense\n";
        while flood.stream.write_all(line.as_bytes()).is_ok() {}
    }));
    // Sends one line without end.
    let mut endless = setup.door();
    others.push(thread::spawn(move || while endless.stream.write_all(&[b'['; 4096]).is_ok() {}));
    // Stops in the middle of a message.
    let mut half = setup.door();
    half.stream.write_all(b"{\"do\":\"can").unwrap();
    // Not text at all, and nested deeper than any message.
    let mut binary = setup.door();
    binary.stream.write_all(&[0xFF, 0, 0xC0, b'\n']).unwrap();
    assert!(matches!(binary.refusal(), Problem::Other { .. }));
    binary.stream.write_all(&[vec![b'['; 5000], vec![b'\n']].concat()).unwrap();
    assert!(matches!(binary.refusal(), Problem::Other { .. }));

    let game = setup.game("a", 6_000_000);
    door.send(&game);
    let seen = door.until(is_loaded);
    assert!(in_order(&seen, &["empty", "starting", "preparing", "sending", "checking", "loaded"]), "{seen:?}");
    assert_eq!(setup.cabinet.game().unwrap().size, 6_000_000);

    // Past the limit, new clients are turned away and old ones stay.
    let crowd: Vec<_> = (0..40).map(|_| setup.door()).collect();
    door.send(&Game { file: "/nowhere".into(), ..game });
    assert_eq!(door.refusal(), Problem::FileMissing);
    drop((crowd, half, binary));
    drop(setup);
    others.into_iter().for_each(|other| other.join().unwrap());
}

#[test]
fn every_client_sees_the_same() {
    let mut setup = Setup::new(Behavior::default());
    setup.timing.in_use = ms(300);
    setup.start();
    let (mut one, mut two) = (setup.door(), setup.door());
    one.until(|now| *now == Now::Empty);
    one.send(&setup.game("a", 50_000));
    let last = |door: &mut Door| door.until(is_loaded).pop();
    assert_eq!(last(&mut one), last(&mut two));
    // The players' time runs out, for both.
    for door in [&mut one, &mut two] {
        assert!(matches!(door.state().now, Now::Loaded { may_be_in_use: false, .. }));
    }
    // One that comes late is told at once.
    assert!(is_loaded(&setup.door().state().now));
    // A refusal is only for the one who asked.
    two.ask(Request::Cancel);
    assert!(matches!(two.refusal(), Problem::Other { .. }));
    one.ask(Request::SetPowerOn { power_on: PowerOn::LastPlayed });
    assert!(matches!(one.next(), Event::State { .. }));
}

#[test]
fn a_second_service_does_not_take_over() {
    let setup = Setup::new(Behavior::default());
    let config = Config {
        socket: setup.folder.join("sock"),
        data: setup.folder.clone(),
        network: "127.0.0.1/32".parse().unwrap(),
        port: 1,
        send_timeout: None,
        boot: String::new(),
        timing: Timing::default(),
        prepare: Arc::new(GameFiles),
        ping: Arc::new(PowerSwitch(setup.cabinet.clone())),
        look_inside: false,
    };
    assert_eq!(Service::start(config).err().unwrap().kind(), io::ErrorKind::AddrInUse);
    assert_eq!(setup.door().state().now, Now::Empty);
}

#[test]
fn too_big_is_known_before_anything_is_lost() {
    let setup = Setup::new(Behavior { memory_megabytes: 1, ..Default::default() });
    let mut door = setup.door();
    door.send(&setup.game("a", 2 << 20));
    assert_eq!(door.refusal(), Problem::TooBig { needs: 2 << 20, has: 1 << 20 });
    assert_eq!(count(&setup, UPLOAD), 0);
}

#[test]
fn a_cabinet_that_goes_silent_or_dark_in_a_send() {
    let setup = Setup::new(Behavior { speed: Some(20_000_000), ..Default::default() });
    let mut door = setup.door();
    let game = setup.game("a", 40_000_000);
    door.send(&game);
    door.until(|now| is_sending(now) && !matches!(now, Now::Sending { sent: 0, .. }));
    setup.cabinet.power(false);
    let expected = Now::Failed { game, problem: Problem::CannotReach, failures: 2, still_loaded: None };
    assert_eq!(door.until(is_failed).last(), Some(&expected));
}

#[test]
fn an_unlock_that_does_not_fit_stops_the_send() {
    let mut setup = Setup::new(Behavior::default());
    setup.prepare = Arc::new(GameFiles);
    setup.start();
    let mut door = setup.door();
    let old = setup.game("old", 50_000);
    door.until(|now| *now == Now::Empty);
    door.send(&old);
    door.until(is_loaded);
    let uploads = count(&setup, UPLOAD);

    // The right name and size, and nothing of the game.
    let mut game = setup.game("fish", 0x10000);
    let mut data = fs::read(&game.file).unwrap();
    data[0xFF00..0xFF0C].copy_from_slice(b"SYSTEM_X_APP");
    data[0xFF30..0xFF50].copy_from_slice(b"The Rumble Fish                 ");
    fs::write(&game.file, data).unwrap();
    fs::File::options().write(true).open(&game.file).unwrap().set_len(134_217_728).unwrap();
    game.options.unlock = true;
    let unknown = Game { options: Options { unlock: true, ..Default::default() }, ..old.clone() };
    for game in [game, unknown] {
        door.send(&game);
        let expected =
            Now::Failed { game, problem: Problem::UnlockFailed, failures: 1, still_loaded: Some(old.clone()) };
        assert_eq!(door.until(is_failed).last(), Some(&expected));
    }
    assert_eq!(count(&setup, UPLOAD), uploads);
    assert!(setup.cabinet.game().unwrap().running, "the old game goes on");
}

#[test]
fn what_cannot_be_prepared_says_why() {
    let setup = Setup::bare(Behavior::default());
    let game = setup.game("a", 50_000);
    let prepare = |game: &Game| GameFiles.prepare(game, &known_cabinet(), &Arc::default()).err();
    assert_eq!(prepare(&game), None);
    let wishes = [
        (Options { free_play: true, ..Default::default() }, FailedOption::FreePlay),
        (Options { mute_attract: true, ..Default::default() }, FailedOption::MuteAttract),
    ];
    for (options, option) in wishes {
        assert_eq!(prepare(&Game { options, ..game.clone() }), Some(Problem::OptionFailed { option }));
    }
    // A saved choice for a game that has no such setting does not keep it from being sent.
    let stale = Options { settings: [("Damage Level".into(), "4 (High)".into())].into(), ..Default::default() };
    assert_eq!(prepare(&Game { options: stale, ..game.clone() }), None);
    assert_eq!(prepare(&Game { file: setup.folder.join("gone"), ..game.clone() }), Some(Problem::FileMissing));
    assert_eq!(prepare(&Game { file: setup.folder.clone(), ..game.clone() }), Some(Problem::FileDamaged));
    assert_eq!(prepare(&setup.game("empty", 0)), Some(Problem::FileDamaged));
}

/// A connection that closes fails at once, but a NetDIMM needs a while to restart.
#[test]
fn the_retry_waits_for_a_cabinet_that_restarts() {
    let mut setup = Setup::bare(Behavior { speed: Some(20_000_000), ..Default::default() });
    // The real ones.
    setup.timing.comeback_limit = Timing::default().comeback_limit;
    setup.timing.retry_pause = Timing::default().retry_pause;
    setup.start();
    let mut door = setup.door();
    door.ask(Request::SetCabinet { cabinet: known_cabinet() });
    door.until(|now| *now == Now::Empty);
    let game = setup.game("a", 20_000_000);
    door.send(&game);
    door.until(|now| matches!(now, Now::Sending { sent, .. } if *sent > 0));
    setup.cabinet.power(false);
    let went = Instant::now();
    door.until(|now| matches!(now, Now::Sending { sent: 0, .. }));
    thread::sleep(Duration::from_secs(10).saturating_sub(went.elapsed()));
    setup.cabinet.power(true);
    let seen = door.until(|now| is_loaded(now) || is_failed(now));
    assert!(went.elapsed() > Duration::from_secs(10));
    assert!(is_loaded(seen.last().unwrap()), "{seen:?}");
    assert_eq!(setup.cabinet.game().unwrap().size, 20_000_000);
}

#[test]
fn canceling_while_waiting_for_the_cabinet_to_come_back() {
    let mut setup = Setup::new(Behavior { speed: Some(20_000_000), ..Default::default() });
    setup.timing.comeback_limit = LONG;
    setup.start();
    let mut door = setup.door();
    door.until(|now| *now == Now::Empty);
    door.send(&setup.game("a", 20_000_000));
    door.until(|now| matches!(now, Now::Sending { sent, .. } if *sent > 0));
    setup.cabinet.power(false);
    door.until(|now| matches!(now, Now::Sending { sent: 0, .. }));
    let asked = Instant::now();
    door.ask(Request::Cancel);
    door.until(|now| matches!(now, Now::Empty | Now::Unreachable { .. }));
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
}

/// Every piece comes in time, but there is no end to them.
#[test]
fn an_answer_that_drips_forever_is_given_up_and_blocks_nobody() {
    let setup = Setup::bare(Behavior { drip: Some(ms(10)), ..Default::default() });
    let mut door = setup.door();
    let start = Instant::now();
    door.ask(Request::SetCabinet { cabinet: known_cabinet() });
    let asked = |setup: &Setup| count(setup, 0x05);
    while asked(&setup) == 0 {
        assert!(start.elapsed() < LONG);
        thread::sleep(ms(5));
    }
    // It is dripping now, and the door is still served.
    let request = Instant::now();
    door.ask(Request::SetPowerOn { power_on: PowerOn::LastPlayed });
    while door.state().power_on != PowerOn::LastPlayed {}
    assert!(request.elapsed() < ms(1000), "{:?}", request.elapsed());
    // It gives up and asks again.
    while asked(&setup) < 2 {
        assert!(start.elapsed() < LONG, "still waiting for the first answer");
        thread::sleep(ms(5));
    }
    setup.cabinet.change(|b| b.drip = None);
    door.until(|now| *now == Now::Empty);
}

#[test]
fn cancel_ends_a_wait_for_a_dripping_answer() {
    let mut setup = Setup::new(Behavior { check_time: LONG, ..Default::default() });
    setup.timing.question_limit = LONG;
    setup.start();
    let mut door = setup.door();
    door.until(|now| *now == Now::Empty);
    door.send(&setup.game("a", 50_000));
    door.until(|now| matches!(now, Now::Checking { .. }));
    setup.cabinet.change(|b| b.drip = Some(ms(10)));
    let before = count(&setup, 0x05);
    while count(&setup, 0x05) <= before {
        thread::sleep(ms(5));
    }
    let asked = Instant::now();
    door.ask(Request::Cancel);
    door.until(|now| *now == Now::Empty);
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
    setup.cabinet.change(|b| b.drip = None);
}

/// A game that says it is Marvel vs. Capcom 2 and carries settings already, in `size` bytes that all look like where
/// they begin.
fn time_waster(setup: &Setup, size: u32) -> Game {
    let mut game = setup.game("waster", 0x1000);
    let mut data = vec![0; 0x1000];
    data[..16].copy_from_slice(b"NAOMI           ");
    data[0x134..0x138].copy_from_slice(b"BBG0");
    data[0x360..0x3D8].fill(0xFF);
    data[0x4FF] = 0xFF;
    for (at, word) in [(0x360, 0x1000), (0x364, 0x0DFC_0000), (0x368, size), (0x420, 0x0DFC_0000)] {
        data[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
    }
    data.resize(0x1000 + size as usize, 0xEE);
    data.extend([0; 64]);
    fs::write(&game.file, data).unwrap();
    game.options.free_play = true;
    game
}

#[test]
fn a_file_made_to_waste_time_is_refused_soon_or_canceled_at_once() {
    let setup = Setup::bare(Behavior::default());
    let game = time_waster(&setup, 4 << 20);
    let start = Instant::now();
    let refused = Some(Problem::OptionFailed { option: FailedOption::FreePlay });
    assert_eq!(GameFiles.prepare(&game, &known_cabinet(), &Arc::default()).err(), refused);
    println!("4 MiB refused after {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(60));

    let game = time_waster(&setup, 1 << 30);
    let canceled = Arc::new(AtomicBool::new(false));
    thread::scope(|scope| {
        let prepare = scope.spawn(|| GameFiles.prepare(&game, &known_cabinet(), &canceled).err());
        thread::sleep(ms(300));
        assert!(!prepare.is_finished(), "the file is large enough to be stopped in the middle");
        canceled.store(true, Ordering::Relaxed);
        let start = Instant::now();
        assert!(prepare.join().unwrap().is_some());
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    });
}
