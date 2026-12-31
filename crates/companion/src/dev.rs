//! For development only: SD cards and a ScreenScraper that are acted out, and a script that plays the person.
//!
//! `BOOTY_DEV` holds the script, one step after another with `;` between them:
//!
//! | Step | |
//! |---|---|
//! | `insert GB NAME`, `booty GB GAMES NAME` | puts in an SD card, a new one or Booty's with some games |
//! | `pull` | takes out the one that was put in last |
//! | `fail STAGE SHARE PROBLEM` | the next work stops there: `fail Writing 0.4 BadCard` |
//! | `version V` | which Booty is on the one that was put in last |
//! | `pick N`, `go`, `keep`, `stop`, `eject`, `update`, `over`, `renew` | the keys on the screens |
//! | `drop FILE FILE`, `hover N` | files let go over the window, or held there |
//! | `known NAME` | a login that was kept from last time |
//! | `login NAME`, `settings`, `report`, `left`, `notice`, `close` | ScreenScraper, Settings, its report, the files left out, the yellow key, back |
//! | `point X`, `step N`, `turn N` | the mouse, the arrows and the wheel on the shelf |
//! | `mark N`, `no`, `remove` | picks a game to be removed, and the two answers |
//! | `wait MS`, `shot FILE`, `size W H`, `quit` | |
//!
//! `BOOTY_DEV_STAGE` and `BOOTY_DEV_PACE` are how many ms a stage and a small step take. With `BOOTY_DEV_NO_SITE` the
//! build cannot download art, and with `BOOTY_DEV_NO_IMAGE` it has no Booty. With `BOOTY_DEV_REAL` the games and the art
//! are really read, from `BOOTY_DEV_FOLDER/1/BOOTY GAMES`.
//! `BOOTY_DEV_AWAY` is then a folder like `Art` with the art of some games, which is moved over as if it were downloaded.
//! With `BOOTY_DEV_BIG` every game of the catalog is there, by name only, with the art that is in that folder.

use crate::{
    desk::World,
    flow::{Flow, Order},
    release::Release,
    renew::Renew,
    window::{App, with_app},
};
use anyhow::{Context, bail};
use booty_cardmaker::{Download, DriveId, Problem, Progress, Sha256, Source, Stage, pretend::Pretend};
use booty_library::{Art, Filter, GameKey, Inside, Library, Places, ReadInside, ReadProblem};
use booty_outfit::{
    AddReport, AddStep, ArtReport, ArtStep, Cancel, Card, CardGame, CardProblem, GameArt, Login, OpenProblem, Outfit,
    RemoveReport, Removing, ScanStep, Setup, Shelf, Site, Space, Stopped, pretend,
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// A new version of this app that takes four seconds to come, and changes nothing.
struct PretendApp;

impl Renew for PretendApp {
    fn fetch(&self, _: &Download, mut at: Box<dyn FnMut(Progress) + Send>) -> Result<PathBuf, Problem> {
        for done in 0..100 {
            at(Progress { stage: Stage::Downloading, done, total: 100 });
            std::thread::sleep(Duration::from_millis(40));
        }
        Ok(PathBuf::from("/new"))
    }

    fn replace(&self, _: &Path) -> std::io::Result<()> {
        if env::var_os("BOOTY_DEV_APP_FAILS").is_some() {
            Err(std::io::Error::other("The disk is full."))
        } else {
            Ok(())
        }
    }

    fn reopen(&self) -> std::io::Result<()> {
        log::info!("the new version opens now");
        Ok(())
    }
}

/// Another outfit on an SD card of a size that makes sense, or with a library too large to have at hand.
struct Staged {
    inner: Box<dyn Outfit>,
    shelf: Option<Mutex<Shelf>>,
    space: Space,
    away: Option<Away>,
}

struct Away {
    folder: PathBuf,
    art: HashMap<i64, Vec<Art>>,
    pace: Duration,
}

struct NameOnly;

impl ReadInside for NameOnly {
    fn read(&self, _: &Path) -> Result<Inside, ReadProblem> {
        Ok(Inside::default())
    }
}

impl Staged {
    fn real(folder: &Path, setup: &Setup, pace: Duration) -> Result<Self, OpenProblem> {
        let space = Space { free: 60_200_000_000, total: 64_000_000_000 };
        let away = env::var_os("BOOTY_DEV_AWAY").map(PathBuf::from).and_then(|away| {
            let places = Places {
                catalog: setup.catalog.clone(),
                media: folder.join("Art"),
                games: folder.join("Games"),
                data: setup.cache.join("away"),
            };
            let art = Library::open(places).ok()?.art().ok()?;
            Some(Away { folder: away, art, pace })
        });
        Ok(Self { inner: Box::new(Card::open(folder, setup)?), shelf: None, space, away })
    }

    fn big(folder: &Path) -> anyhow::Result<Self> {
        let games = folder.join("Games");
        for name in include_str!("../../door/dev/big.txt").lines() {
            std::fs::write(games.join(name), "a pretend game")?;
        }
        let data = folder.with_file_name("data");
        std::fs::create_dir_all(&data)?;
        let places = Places { catalog: crate::places::catalog()?, media: folder.join("Art"), games, data };
        let library = Library::open(places)?;
        library.scan(&NameOnly, |_| ())?;
        let games = library.games(&Filter::default()).into_iter().map(|look| CardGame {
            key: look.key.clone(),
            title: look.title.clone(),
            system: look.system,
            known: matches!(look.key, GameKey::Catalog(_)),
            damaged: false,
            files: Vec::new(),
            bytes: 0,
            art: GameArt::default(),
            look,
        });
        let shelf = Shelf { games: games.collect(), ..Shelf::default() };
        let space = Space { free: 201_000_000_000, total: 256_000_000_000 };
        Ok(Self {
            inner: Box::new(pretend::Card::new(folder, 0, Duration::ZERO)),
            shelf: Some(Mutex::new(shelf)),
            space,
            away: None,
        })
    }
}

impl Outfit for Staged {
    fn folder(&self) -> &Path {
        self.inner.folder()
    }
    fn shelf(&self) -> Shelf {
        let shelf = self.shelf.as_ref().map(|shelf| shelf.lock().unwrap_or_else(PoisonError::into_inner).clone());
        shelf.unwrap_or_else(|| self.inner.shelf())
    }
    fn space(&self) -> Result<Space, CardProblem> {
        Ok(self.space)
    }
    fn scan(&self, cancel: &Cancel, step: &mut dyn FnMut(ScanStep)) -> Result<Shelf, Stopped> {
        if self.shelf.is_some() { Ok(self.shelf()) } else { self.inner.scan(cancel, step) }
    }
    fn add(&self, dropped: &[PathBuf], cancel: &Cancel, step: &mut dyn FnMut(AddStep)) -> AddReport {
        let Some(away) = &self.away else { return self.inner.add(dropped, cancel, step) };
        // As slow as an SD card, more or less.
        self.inner.add(dropped, cancel, &mut |now| {
            step(now);
            std::thread::sleep(away.pace / 30);
        })
    }
    fn remove(&self, games: &[GameKey], cancel: &Cancel, step: &mut dyn FnMut(Removing)) -> RemoveReport {
        let Some(shelf) = &self.shelf else { return self.inner.remove(games, cancel, step) };
        shelf.lock().unwrap_or_else(PoisonError::into_inner).games.retain(|game| !games.contains(&game.key));
        RemoveReport { removed: games.to_vec(), stopped: None }
    }
    fn fetch_art(&self, login: Option<&Login>, cancel: &Cancel, step: &mut dyn FnMut(ArtStep)) -> ArtReport {
        let Some(away) = &self.away else { return self.inner.fetch_art(login, cancel, step) };
        let mut report = ArtReport::default();
        let lacking = self.inner.shelf().games.into_iter().filter(|game| game.art.have < game.art.of);
        let jobs: Vec<_> = lacking
            .filter_map(|game| match game.key {
                GameKey::Catalog(id) => Some((away.art.get(&id)?, game)),
                _ => None,
            })
            .collect();
        let of = jobs.iter().map(|(art, _)| art.len()).sum();
        let total = jobs.iter().flat_map(|(art, _)| art.iter()).map(|art| art.bytes).sum();
        for (art, game) in jobs {
            for one in art {
                let (title, done) = (game.title.clone(), report.got);
                step(ArtStep::Coming { title, done, of, bytes: report.bytes, total });
                std::thread::sleep(away.pace);
                for file in
                    [Some(&one.path), one.clip.as_ref().and_then(|clip| clip.poster.as_ref())].into_iter().flatten()
                {
                    let to = self.folder().join("Art").join(file);
                    let _ = to.parent().map(std::fs::create_dir_all);
                    let _ = std::fs::rename(away.folder.join(file), to);
                }
                report.got += 1;
                report.bytes += one.bytes;
            }
            let _ = self.inner.scan(cancel, &mut |_| ());
            step(ArtStep::GameDone { key: game.key });
        }
        report
    }
}

struct Actors {
    pretend: Pretend,
    last: Option<DriveId>,
    games: Arc<AtomicUsize>,
}

thread_local! {
    static STAGE: RefCell<Option<Actors>> = const { RefCell::new(None) };
}

/// `None` without a script: then even this build works on the real things.
pub fn world() -> anyhow::Result<Option<World>> {
    let Ok(script) = env::var("BOOTY_DEV") else { return Ok(None) };
    let ms = |name: &str, usual: u64| {
        Duration::from_millis(env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(usual))
    };
    let folder = env::var_os("BOOTY_DEV_FOLDER").map_or_else(|| env::temp_dir().join("booty-dev"), PathBuf::from);
    let pretend = Pretend::new(&folder, ms("BOOTY_DEV_STAGE", 4000));
    let games = Arc::new(AtomicUsize::new(0));
    let (pace, count) = (ms("BOOTY_DEV_PACE", 40), games.clone());
    let there = |name: &str| env::var_os(name).is_some();
    let site: Arc<dyn Site> =
        if there("BOOTY_DEV_NO_SITE") { Arc::new(pretend::NoSite) } else { Arc::new(pretend::Site) };
    let real = there("BOOTY_DEV_REAL").then(|| folder.join("cache"));
    let newer_games = real.is_some().then(crate::newer_games::address).flatten();
    let big = there("BOOTY_DEV_BIG");
    let file =
        |name: &str| Download { from: Source::Web(format!("https://example.com/{name}")), sha256: Sha256([0; 32]) };
    let release = if there("BOOTY_DEV_OLD_APP") {
        Release { beyond: Some("0.3.0".into()), ..Release::default() }
    } else {
        let update = Some((file("Booty-0.2.0.booty"), "0.2.0".into()));
        Release { image: Some(file("booty.img.xz")), update, ..Release::default() }
    };
    let app = env::var("BOOTY_DEV_NEW_APP").ok().map(|version| (version, Some(file("app"))));
    let release = Release { app, ..release };
    let known = if there("BOOTY_DEV_OFFLINE") { Err(Problem::Offline) } else { Ok(release) };
    let world = World {
        maker: pretend.maker(),
        site,
        open: Arc::new(move |folder| {
            Ok(match &real {
                _ if big => {
                    Arc::new(Staged::big(folder).map_err(|e| OpenProblem::Catalog(e.to_string()))?) as Arc<dyn Outfit>
                }
                Some(cache) => {
                    let catalog = crate::places::catalog().map_err(|e| OpenProblem::Catalog(e.to_string()))?;
                    Arc::new(Staged::real(folder, &Setup { catalog, cache: cache.clone() }, pace)?)
                }
                None => Arc::new(pretend::Card::new(folder, count.load(Ordering::Relaxed), pace)),
            })
        }),
        newer_games: newer_games.map(|address| Arc::new(move || crate::newer_games::look(address)) as _),
        newest: (!there("BOOTY_DEV_NO_IMAGE")).then(|| Arc::new(move || known.clone()) as _),
        renew: (!there("BOOTY_DEV_NO_RENEW")).then(|| Arc::new(PretendApp) as _),
        keychain: false,
    };
    STAGE.set(Some(Actors { pretend, last: None, games }));
    let steps: VecDeque<String> =
        script.split(';').map(|step| step.trim().to_owned()).filter(|step| !step.is_empty()).collect();
    slint::Timer::single_shot(Duration::from_millis(300), move || play(steps));
    Ok(Some(world))
}

fn play(mut steps: VecDeque<String>) {
    let Some(step) = steps.pop_front() else { return };
    let mut words = step.split_whitespace();
    let wait = match (words.next(), words.next()) {
        (Some("wait"), Some(ms)) => ms.parse().unwrap_or(0),
        _ => {
            if let Err(why) = perform(&step) {
                log::error!("`{step}`: {why:#}");
            }
            30
        }
    };
    slint::Timer::single_shot(Duration::from_millis(wait), move || play(steps));
}

fn perform(step: &str) -> anyhow::Result<()> {
    let (word, rest) = step.split_once(' ').unwrap_or((step, ""));
    let mut parts = rest.split_whitespace();
    let mut number = || parts.next().and_then(|n| n.parse::<f32>().ok()).context("a number is missing");
    match word {
        "insert" => {
            let size = number()? as u64;
            stage(|s| s.last = Some(s.pretend.insert(&rest_after(rest, 1), size)));
        }
        "booty" => {
            let (size, games) = (number()? as u64, number()? as usize);
            stage(|s| {
                s.games.store(games, Ordering::Relaxed);
                let id = s.pretend.insert_booty(&rest_after(rest, 2), size);
                s.pretend.set_version(&id, "0.2.0");
                s.last = Some(id);
            });
        }
        "version" => stage(|s| s.last.iter().for_each(|id| s.pretend.set_version(id, rest))),
        "pull" => stage(|s| s.last.iter().for_each(|id| s.pretend.remove(id))),
        "fail" => {
            let [stage_name, share, problem] = rest.split_whitespace().collect::<Vec<_>>()[..] else {
                bail!("a stage, a share and a problem");
            };
            let at = match stage_name {
                "Downloading" => Stage::Downloading,
                "Asking" => Stage::Asking,
                "Writing" => Stage::Writing,
                "CheckingCard" => Stage::CheckingCard,
                _ => bail!("no such stage"),
            };
            let problem = match problem {
                "BadCard" => Problem::BadCard,
                "Offline" => Problem::Offline,
                "NotAllowed" => Problem::NotAllowed,
                "InUse" => Problem::InUse,
                "Locked" => Problem::Locked,
                _ => bail!("no such problem"),
            };
            let share = share.parse()?;
            stage(|s| s.pretend.fail(at, share, problem));
        }
        "pick" => {
            let n = number()? as usize;
            flow(move |f| f.pick(n));
        }
        "go" => flow(Flow::again),
        "keep" => flow(Flow::keep),
        "eject" => flow(Flow::eject),
        "mark" => {
            let n = number()? as usize;
            with_app(move |app| app.pick_game(Some(n)));
        }
        "no" => flow(Flow::keep),
        "remove" => flow(Flow::remove),
        "update" => flow(Flow::update),
        "renew" => flow(Flow::update_app),
        "over" => flow(Flow::start_over),
        "notice" => flow(Flow::notice_key),
        "stop" => {
            flow(|f| if matches!(f.scene, crate::flow::Scene::Making { .. }) { f.stop_making() } else { f.stop() })
        }
        "settings" => flow(|f| {
            f.settings();
            Vec::new()
        }),
        "report" => flow(Flow::report),
        "left" => flow(|f| {
            f.see_left_out();
            Vec::new()
        }),
        "close" => flow(|f| {
            f.close_over();
            Vec::new()
        }),
        "drop" => {
            let files = rest.split_whitespace().map(PathBuf::from).collect();
            with_app(|app| app.drop_files(files));
        }
        "hover" => {
            let n = number()? as usize;
            with_app(move |app| app.hover(n));
        }
        "login" => {
            let name = rest.to_owned();
            with_app(|app| app.sign_in(name, "pretend".into()));
        }
        "known" => {
            let name = rest.to_owned();
            with_app(move |app| app.know(&name));
        }
        "point" | "turn" | "step" => {
            let (n, word) = (number()?, word.to_owned());
            with_app(move |app| {
                let window = app.window.as_weak();
                // The window calls the app back, so it is asked once the app is free.
                slint::Timer::single_shot(Duration::ZERO, move || {
                    let Some(window) = window.upgrade() else { return };
                    let shelf = window.global::<crate::screens::ShelfView>();
                    match word.as_str() {
                        "point" => shelf.invoke_pointed(n),
                        "turn" => shelf.invoke_turned(n),
                        _ => shelf.invoke_step(n as i32),
                    }
                });
            });
        }
        "size" => {
            let size = slint::PhysicalSize::new(number()? as u32, number()? as u32);
            with_app(move |app| app.window.window().set_size(size));
        }
        "shot" => {
            let file = rest.to_owned();
            with_app(move |app| {
                if let Err(why) = shot(app, &file) {
                    log::error!("no picture {file}: {why:#}");
                }
            });
        }
        "quit" => slint::quit_event_loop()?,
        _ => bail!("no such step"),
    }
    Ok(())
}

fn rest_after(text: &str, words: usize) -> String {
    text.split_whitespace().skip(words).collect::<Vec<_>>().join(" ")
}

fn stage(what: impl FnOnce(&mut Actors)) {
    STAGE.with_borrow_mut(|stage| {
        if let Some(stage) = stage {
            what(stage);
        }
    });
}

fn flow(what: impl FnOnce(&mut Flow) -> Vec<Order> + 'static) {
    with_app(move |app| {
        let orders = what(&mut app.flow);
        app.follow(orders);
    });
}

fn shot(app: &App, file: &str) -> anyhow::Result<()> {
    let picture = app.window.window().take_snapshot()?;
    let (width, height) = (picture.width(), picture.height());
    image::save_buffer(file, picture.as_bytes(), width, height, image::ExtendedColorType::Rgba8)?;
    Ok(())
}
