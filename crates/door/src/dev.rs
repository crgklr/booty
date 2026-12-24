//! Stand-ins while the door is built: a library in a temporary folder, a pretend cabinet service, and a way to
//! jump to any screen.
//!
//! Only in builds with the `dev` feature, which refuses to compile without debug assertions, so no release has it.
//!
//! | Variable | Means |
//! |---|---|
//! | `BOOTY_DEV_LIBRARY` | `mine` (the files in `BOOTY_TEST_ROMS`), `big` (every game in the catalog), `none`, or a number: that many of the files |
//! | `BOOTY_DEV_FOLDER` | Where that library is made. The next run with the same folder finds the owner's data again |
//! | `BOOTY_DEV_FAVORITES` | Catalog numbers of the favorites, `135` when not set |
//! | `BOOTY_DEV_CABINET` | What the pretend service starts with; see [`Script`]. Not set: the real service is used |
//! | `BOOTY_DEV_TROUBLE` | How its sends end: a problem's name, `connection_lost@64` to get that far, or `refuse:cannot_reach` |
//! | `BOOTY_DEV_LINE` | Stands in for the one line on every game's page |
//! | `BOOTY_DEV_PLAIN` | Set to anything, still blocks are drawn anew for every frame instead of being kept |
//! | `BOOTY_DEV_SIZE` | The display to pretend, such as `1024x600`. Set `SLINT_SCALE_FACTOR` to match, as `tools/look.sh` does |
//! | `BOOTY_DEV_SCREEN` | A screen to open at once; see `app/jump.rs` |

#[cfg(not(debug_assertions))]
compile_error!("the `dev` feature must never be in a release build");

use crate::cabinet::{Heard, Service};
use anyhow::{Context, anyhow};
use booty_library::{GameKey, Inside, Library, Places, ReadInside, ReadProblem, RomReader};
use booty_proto::{Cabinet, FailedOption, Game, Now, PowerOn, Problem, Request, State, System};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

// ---- the library

/// Goes by the filename alone, for the pretend files of the big library.
struct NameOnly;

impl ReadInside for NameOnly {
    fn read(&self, _: &Path) -> Result<Inside, ReadProblem> {
        Ok(Inside::default())
    }
}

/// The real library code on a Games folder and owner's data made for this run.
pub fn library() -> anyhow::Result<Library> {
    let base = env::var_os("BOOTY_DEV_FOLDER")
        .map_or_else(|| env::temp_dir().join(format!("booty-dev-{}", std::process::id())), PathBuf::from);
    let places = Places { games: base.join("Games"), data: base.join("data"), ..Places::from_env() };
    fs::create_dir_all(&places.games)?;
    fs::create_dir_all(&places.data)?;
    if is_big() {
        for name in include_str!("../dev/big.txt").lines() {
            fs::write(places.games.join(name), "a pretend game")?;
        }
    } else {
        let mine = PathBuf::from(env::var_os("BOOTY_TEST_ROMS").context("BOOTY_TEST_ROMS is not set")?);
        let mut files: Vec<_> = fs::read_dir(mine)?.map(|f| f.map(|f| f.path())).collect::<Result<_, _>>()?;
        files.sort();
        let most = match which().as_str() {
            "mine" => files.len(),
            "none" => 0,
            n => n.parse().context("BOOTY_DEV_LIBRARY is not one of its values")?,
        };
        for file in files.iter().take(most) {
            let link = places.games.join(file.file_name().context("a file with no name")?);
            if !link.exists() {
                std::os::unix::fs::symlink(file, link)?;
            }
        }
    }
    let library = Library::open(places)?;
    for id in env::var("BOOTY_DEV_FAVORITES").unwrap_or_else(|_| "135".into()).split(',').filter(|id| !id.is_empty()) {
        library.set_favorite(&GameKey::Catalog(id.parse()?), true)?;
    }
    Ok(library)
}

pub fn reader() -> Arc<dyn ReadInside> {
    if is_big() { Arc::new(NameOnly) } else { Arc::new(RomReader) }
}

fn which() -> String {
    env::var("BOOTY_DEV_LIBRARY").unwrap_or_else(|_| "mine".into())
}

fn is_big() -> bool {
    which() == "big"
}

pub fn change_line(mut page: booty_library::GamePage) -> booty_library::GamePage {
    if let Ok(line) = env::var("BOOTY_DEV_LINE") {
        page.highlight = Some(booty_library::Highlight::Line(line));
    }
    page
}

/// A video decoder that fails, to see the door go on without it: `BOOTY_DEV_DECODER` is `missing`, `failing` (after a
/// second), `silent`, or `stalling` or `hanging` (after two).
pub fn broken_decoder() -> Option<&'static str> {
    Some(match env::var("BOOTY_DEV_DECODER").ok()?.as_str() {
        "missing" => "nosuchdecoder",
        "failing" => "avdec_h264 ! identity error-after=30",
        "silent" => "avdec_h264 ! valve drop=true",
        "stalling" => "avdec_h264 ! identity name=stall",
        "hanging" => "avdec_h264 ! identity name=hang",
        _ => return None,
    })
}

/// After 60 pictures the `stalling` decoder loses the rest, and the `hanging` one never returns, even when stopped.
pub fn stall_decoder(pipeline: &gstreamer::Pipeline) {
    use gstreamer::{PadProbeReturn, PadProbeType, prelude::*};
    let named = |name| pipeline.by_name(name).and_then(|e| e.static_pad("src"));
    let (stall, hang) = (named("stall"), named("hang"));
    let hangs = hang.is_some();
    let Some(pad) = stall.or(hang) else { return };
    let count = std::sync::atomic::AtomicU32::new(0);
    pad.add_probe(PadProbeType::BUFFER, move |_, _| match count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
        ..60 => PadProbeReturn::Ok,
        _ if hangs => loop {
            thread::park();
        },
        _ => PadProbeReturn::Drop,
    });
}

/// The drawing thread stops for good after this many seconds: `BOOTY_DEV_FREEZE`.
pub fn freeze(running: Duration) {
    let after = env::var("BOOTY_DEV_FREEZE").ok().and_then(|s| s.parse().ok()).map(Duration::from_secs);
    while after.is_some_and(|after| running > after) {
        thread::sleep(Duration::from_secs(1));
    }
}

// ---- the cabinet service

/// What the pretend service starts with:
///
/// `none` (no cabinet set up), `off`, `empty`, `loaded:146`, `starting:114`, `preparing:114`, `sending:114` (which goes
/// on to the end), `sending:114@64` (which stays there), `checking:114`, `failed:114:connection_lost:2@64`.
/// Anything but `none`, `off` and `empty` can end in `+146`: the game that was there before.
#[derive(Debug, Clone, PartialEq)]
struct Script {
    what: String,
    game: Option<i64>,
    problem: Option<Problem>,
    failures: u32,
    percent: Option<u64>,
    before: Option<i64>,
}

fn read_script(text: &str) -> anyhow::Result<Script> {
    let (text, before) = text.split_once('+').map_or((text, None), |(t, b)| (t, Some(b)));
    let (text, percent) = text.split_once('@').map_or((text, None), |(t, p)| (t, Some(p)));
    let mut parts = text.split(':');
    Ok(Script {
        what: parts.next().unwrap_or_default().into(),
        game: parts.next().map(str::parse).transpose()?,
        problem: parts.next().map(problem).transpose()?,
        failures: parts.next().map_or(Ok(1), str::parse)?,
        percent: percent.map(str::parse).transpose()?,
        before: before.map(str::parse).transpose()?,
    })
}

fn problem(name: &str) -> anyhow::Result<Problem> {
    Ok(match name {
        "busy" => Problem::Busy,
        "cannot_reach" => Problem::CannotReach,
        "file_missing" => Problem::FileMissing,
        "file_damaged" => Problem::FileDamaged,
        "wrong_system" => Problem::WrongSystem { needs: System::Naomi2 },
        "too_big" => Problem::TooBig { needs: 512 << 20, has: 256 << 20 },
        "unlock_failed" => Problem::UnlockFailed,
        "connection_lost" => Problem::ConnectionLost,
        "memory_check_failed" => Problem::MemoryCheckFailed,
        "needs_power_cycle" => Problem::NeedsPowerCycle,
        "free_play_failed" => Problem::OptionFailed { option: FailedOption::FreePlay },
        "mute_failed" => Problem::OptionFailed { option: FailedOption::MuteAttract },
        "other" => Problem::Other { detail: "made up".into() },
        _ => return Err(anyhow!("there is no problem called {name}")),
    })
}

const TOTAL: u64 = 143 << 20;
const SPEED: u64 = 11 << 20;

struct Pretend<H> {
    state: State,
    heard: H,
    trouble: Option<String>,
    failures: u32,
}

/// Plays the cabinet service's part. `None` when no pretend cabinet was asked for.
pub fn cabinet(heard: impl Fn(Heard) + Send + 'static) -> anyhow::Result<Option<Service>> {
    let Ok(script) = env::var("BOOTY_DEV_CABINET") else { return Ok(None) };
    let script = read_script(&script)?;
    let (requests, inbox) = mpsc::channel();
    let cabinet = Cabinet {
        name: "Main cabinet".into(),
        address: "192.168.1.50".into(),
        system: System::Naomi,
        key_chip: true,
        skip_memory_check: false,
        region: Default::default(),
    };
    let state =
        State { cabinet: (script.what != "none").then_some(cabinet), power_on: PowerOn::Nothing, now: Now::Empty };
    let pretend = Pretend { state, heard, trouble: env::var("BOOTY_DEV_TROUBLE").ok(), failures: 0 };
    thread::spawn(move || pretend.run(&script, &inbox));
    Ok(Some(Service::new(requests)))
}

fn game(id: i64) -> Game {
    let file = format!("/games/{id}.bin").into();
    Game { id: Some(id), title: format!("Game {id}"), system: System::Naomi, file, options: Default::default() }
}

fn sending(game: Game, percent: u64) -> Now {
    Now::Sending { game, sent: (TOTAL * percent).div_ceil(100), total: TOTAL, bytes_per_second: 1 << 20 }
}

impl<H: Fn(Heard)> Pretend<H> {
    fn tell(&mut self, now: Now) {
        self.state.now = now;
        (self.heard)(Heard::State(Box::new(self.state.clone())));
    }

    fn run(mut self, script: &Script, inbox: &mpsc::Receiver<Request>) {
        let wanted = game(script.game.unwrap_or(114));
        let before = script.before.map(game);
        if !matches!(script.what.as_str(), "none" | "off" | "empty" | "loaded") {
            self.tell(Now::Starting { game: wanted.clone(), replaces: before });
        }
        match script.what.as_str() {
            "none" => self.tell(Now::NoCabinet),
            "off" => self.tell(Now::Unreachable { last: None }),
            "loaded" => self.tell(Now::Loaded { game: wanted, may_be_in_use: true }),
            "starting" => {}
            "preparing" => self.tell(Now::Preparing { game: wanted }),
            "sending" => match script.percent {
                Some(percent) => self.tell(sending(wanted, percent)),
                None => self.send(wanted, inbox),
            },
            "checking" => {
                self.tell(sending(wanted.clone(), 100));
                self.tell(Now::Checking { game: wanted });
            }
            "failed" => {
                if let Some(percent) = script.percent {
                    self.tell(sending(wanted.clone(), percent));
                }
                let problem = script.problem.clone().unwrap_or(Problem::ConnectionLost);
                self.tell(Now::Failed { game: wanted, problem, failures: script.failures, still_loaded: None });
            }
            _ => self.tell(Now::Empty),
        }
        while let Ok(request) = inbox.recv() {
            self.obey(request, inbox);
        }
    }

    fn obey(&mut self, request: Request, inbox: &mpsc::Receiver<Request>) {
        match request {
            Request::Send { game } => match self.trouble.as_deref().and_then(|t| t.strip_prefix("refuse:")) {
                Some(name) => (self.heard)(Heard::Refused(problem(name).unwrap_or(Problem::CannotReach))),
                None => self.send(game, inbox),
            },
            Request::Cancel => self.tell(Now::Empty),
            Request::Find => {
                thread::sleep(Duration::from_secs(3));
                (self.heard)(Heard::Found(vec!["192.168.1.50".into()]));
            }
            Request::SetCabinet { cabinet } => {
                self.state.cabinet = Some(cabinet);
                let now = if self.state.now == Now::NoCabinet { Now::Empty } else { self.state.now.clone() };
                self.tell(now);
            }
            Request::SetPowerOn { power_on } => {
                self.state.power_on = power_on;
                let now = self.state.now.clone();
                self.tell(now);
            }
        }
    }

    /// True if the owner canceled while it waited.
    fn wait(inbox: &mpsc::Receiver<Request>, time: Duration) -> bool {
        matches!(inbox.recv_timeout(time), Ok(Request::Cancel))
    }

    fn send(&mut self, game: Game, inbox: &mpsc::Receiver<Request>) {
        let before = self.state.now.clone();
        let replaces = if let Now::Loaded { game, .. } = &before { Some(game.clone()) } else { None };
        self.tell(Now::Starting { game: game.clone(), replaces });
        if Self::wait(inbox, Duration::from_secs(3)) {
            return self.tell(before);
        }
        self.tell(Now::Preparing { game: game.clone() });
        if Self::wait(inbox, Duration::from_millis(900)) {
            return self.tell(before);
        }
        let (trouble, stops_at) = match self.trouble.as_deref().map(|t| t.split_once('@').unwrap_or((t, "0"))) {
            Some((name, percent)) => (problem(name).ok(), percent.parse().unwrap_or(0)),
            None => (None, 101),
        };
        let mut sent = 0;
        while sent < TOTAL {
            if sent * 100 / TOTAL >= stops_at {
                break;
            }
            self.tell(Now::Sending { game: game.clone(), sent, total: TOTAL, bytes_per_second: SPEED });
            if Self::wait(inbox, Duration::from_millis(250)) {
                self.tell(Now::Unreachable { last: None });
                thread::sleep(Duration::from_millis(400));
                return self.tell(Now::Empty);
            }
            sent += SPEED / 4;
        }
        if let Some(problem) = trouble {
            self.failures += 1;
            return self.tell(Now::Failed { game, problem, failures: self.failures, still_loaded: None });
        }
        self.tell(Now::Checking { game: game.clone() });
        thread::sleep(Duration::from_secs(2));
        self.tell(Now::Loaded { game, may_be_in_use: true });
    }
}

// ---- jumping to a screen

#[derive(Debug, Clone, PartialEq)]
pub enum Jump {
    /// The splash, stopped at a moment.
    Splash(Duration),
    /// Home on its way in, stopped with this much still to go.
    Arriving(f32),
    /// A screen and what it shows, such as `shelf`, `all`, `146`.
    Open(Vec<String>),
}

pub fn size() -> Option<slint::PhysicalSize> {
    let text = env::var("BOOTY_DEV_SIZE").ok()?;
    let (width, height) = text.split_once('x')?;
    Some(slint::PhysicalSize::new(width.parse().ok()?, height.parse().ok()?))
}

pub fn jump() -> anyhow::Result<Option<Jump>> {
    env::var("BOOTY_DEV_SCREEN").ok().map(|text| read_jump(&text)).transpose()
}

fn read_jump(text: &str) -> anyhow::Result<Jump> {
    match text.split_once('@') {
        Some(("splash", moment)) => Ok(Jump::Splash(Duration::from_millis(moment.parse()?))),
        Some(("arriving", moment)) => Ok(Jump::Arriving(moment.parse()?)),
        Some((screen, _)) => Err(anyhow!("no moments in {screen}")),
        None => Ok(Jump::Open(text.split(':').map(Into::into).collect())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_are_read_or_refused() {
        assert_eq!(read_jump("splash@1200").unwrap(), Jump::Splash(Duration::from_millis(1200)));
        assert_eq!(read_jump("shelf:all:146").unwrap(), Jump::Open(vec!["shelf".into(), "all".into(), "146".into()]));
        assert!(read_jump("home@3").is_err());
    }

    #[test]
    fn scripts_are_read_or_refused() {
        let script = read_script("failed:114:connection_lost:2@64+146").unwrap();
        assert_eq!((script.game, script.failures, script.percent, script.before), (Some(114), 2, Some(64), Some(146)));
        assert_eq!(script.problem, Some(Problem::ConnectionLost));
        assert!(read_script("failed:114:bad_luck").is_err());
    }
}
