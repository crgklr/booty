//! Does what the flow orders, each on a thread of its own, and sends back news. Nothing here draws or decides.

use crate::{
    flow::{CannotOpen, News, Opened, Order},
    keychain,
    release::Release,
    renew::Renew,
    report,
};
use booty_cardmaker::{CardMaker, Download, Drive, Event, Job, Problem, Watch};
use booty_outfit::{AddStep, ArtStep, Cancel, GameKey, Login, OpenProblem, Outfit, Shelf, Site, Stopped};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
};

type Open = dyn Fn(&Path) -> Result<Arc<dyn Outfit>, OpenProblem> + Send + Sync;

type Look = dyn Fn() -> Result<Release, Problem> + Send + Sync;

/// What the app is made on: the real things, or in development pretend ones.
#[derive(Clone)]
pub struct World {
    pub maker: CardMaker,
    pub site: Arc<dyn Site>,
    /// Opens the games drive that is at this folder.
    pub open: Arc<Open>,
    /// Asks for a newer list of games. `true`: there is one now, and `open` uses it from then on.
    pub newer_games: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// Asks what the newest Booty is. Without it, this app has nothing to write.
    pub newest: Option<Arc<Look>>,
    /// Without it, this app cannot replace itself.
    pub renew: Option<Arc<dyn Renew>>,
    /// The login is kept in the system's keychain.
    pub keychain: bool,
}

type Tell = Arc<dyn Fn(u64, News) + Send + Sync>;

pub struct Desk {
    world: World,
    send: Tell,
    /// Counts the SD cards opened. News of an earlier one is old.
    round: u64,
    shared: Arc<Shared>,
    job: Option<Job>,
    cancel: Cancel,
    /// Of the copying alone. Art can come at the same time.
    adding: Cancel,
    /// Threads that have a file on the SD card open, and are about to close it.
    leaving: Vec<JoinHandle<()>>,
    _watch: Watch,
}

#[derive(Default)]
struct Shared {
    card: Mutex<Option<(booty_cardmaker::Card, Arc<dyn Outfit>)>>,
    login: Mutex<Option<Login>>,
    /// Held from a look at the shelf until it is sent. Copying and art both send it, and an older one must not come last.
    shelf: Mutex<()>,
}

fn held<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// For the log: how each thing ended. Never who is signed in, and not each step of the way.
fn note(news: &News) {
    match news {
        News::Newest(end) => log::info!("the newest: {end:?}"),
        News::AppFetched(end) => log::info!("the new app: {end:?}"),
        News::AppReplaced(end) => log::info!("the new app is in place: {end:?}"),
        News::Reported(end) => log::info!("the report: {end:?}"),
        News::Made(end) => log::info!("the SD card is made: {end:?}"),
        News::Updated(end) => log::info!("the SD card is updated: {end:?}"),
        News::Opened(end) => log::info!("the SD card is open: {end:?}"),
        News::Scanned(Err(why)) => log::warn!("the SD card was not read: {why:?}"),
        News::Added(report, ..) => log::info!("copied: {report:?}"),
        News::Removed(report, ..) => log::info!("removed: {report:?}"),
        News::ArtDone(report, ..) => log::info!("the art: {report:?}"),
        News::SignedIn(end) => log::info!("signed in: {:?}", end.as_ref().map(|_| ())),
        News::Ejected(end) => log::info!("ejected: {end:?}"),
        _ => {}
    }
}

impl Desk {
    /// `send` is called from many threads, with the round the news belongs to.
    pub fn new(world: World, send: impl Fn(u64, News) + Send + Sync + 'static) -> Self {
        let send: Tell = Arc::new(move |round, news| {
            note(&news);
            send(round, news);
        });
        let shared = Arc::new(Shared::default());
        let tell = send.clone();
        let watch = world.maker.watch(move |drives| {
            let drives = drives.inspect_err(|e| log::warn!("cannot look for SD cards: {e}")).unwrap_or_default();
            tell(ALWAYS, News::Drives(drives));
        });
        let (tell, know, keychain) = (send.clone(), shared.clone(), world.keychain);
        thread::spawn(move || {
            let login = if keychain { keychain::load() } else { None };
            let name = login.as_ref().map(|login| login.name().to_owned());
            if login.is_some() {
                *held(&know.login) = login;
            }
            tell(ALWAYS, News::Known(name));
        });
        let desk = Self {
            world,
            send,
            round: 1,
            shared,
            job: None,
            cancel: Cancel::new(),
            adding: Cancel::new(),
            leaving: Vec::new(),
            _watch: watch,
        };
        desk.look();
        desk
    }

    /// Whether news of this round is about the SD card that is open now.
    pub fn is_now(&self, round: u64) -> bool {
        round == ALWAYS || round == self.round
    }

    /// The next eject or removal waits for these.
    pub fn wait_for(&mut self, leaving: Vec<JoinHandle<()>>) {
        self.leaving = leaving;
    }

    /// Every order but `Quit`, which is the window's.
    pub fn take(&mut self, order: Order) {
        log::info!("to do: {order:?}");
        match order {
            Order::Look => self.look(),
            Order::FetchApp(file) => self.fetch_app(file),
            Order::ReplaceApp(file) => self.replace_app(file),
            Order::Reopen => {
                if let Some(Err(why)) = self.world.renew.as_ref().map(|app| app.reopen()) {
                    log::error!("the new version does not open: {why}");
                }
            }
            Order::Make(drive, image) => self.make(&drive, image),
            Order::Update(update) => self.update(update),
            Order::Open(drive) => self.open(drive),
            Order::Add(files) => self.add(files),
            Order::Art => self.art(),
            Order::Remove(games) => self.remove(games),
            Order::StopAdding => self.adding.cancel(),
            Order::Stop => {
                self.cancel.cancel();
                self.adding.cancel();
                if let Some(job) = &self.job {
                    job.cancel();
                }
            }
            Order::Eject(id) => {
                let (maker, shared, tell) = (self.world.maker.clone(), self.shared.clone(), self.teller());
                let leaving = std::mem::take(&mut self.leaving);
                thread::spawn(move || {
                    // A file that is still open would make the system say that the SD card is in use.
                    leaving.into_iter().for_each(|reader| drop(reader.join()));
                    let end = maker.eject(&id);
                    if end.is_ok() {
                        *held(&shared.card) = None;
                    }
                    tell(News::Ejected(end));
                });
            }
            Order::SignOut => {
                *held(&self.shared.login) = None;
                if self.world.keychain {
                    thread::spawn(keychain::forget);
                }
            }
            Order::Report(drive) => {
                let open = held(&self.shared.card).as_ref().map(|(card, _)| card.games_drive().to_owned());
                let tell = self.send.clone();
                thread::spawn(move || {
                    let end = report::save(open.or(drive).as_deref()).inspect(|file| {
                        // It is there all the same, and the key says where.
                        if let Err(why) = report::show(file) {
                            log::warn!("cannot show the report: {why}");
                        }
                    });
                    tell(ALWAYS, News::Reported(end.map(drop).map_err(|why| why.to_string())));
                });
            }
            Order::Quit => {}
        }
    }

    /// As if this login came out of the keychain.
    #[cfg(feature = "dev")]
    pub fn know(&self, name: &str) {
        *held(&self.shared.login) = Some(Login::new(name, "pretend"));
        (self.send)(ALWAYS, News::Known(Some(name.to_owned())));
    }

    pub fn sign_in(&self, name: String, password: String) {
        let (site, shared, tell, keep) =
            (self.world.site.clone(), self.shared.clone(), self.send.clone(), self.world.keychain);
        thread::spawn(move || {
            let login = Login::new(&*name, &*password);
            let end = site.sign_in(&login).map(|_| login.name().to_owned());
            if end.is_ok() {
                *held(&shared.login) = Some(login);
            }
            let good = end.is_ok();
            tell(ALWAYS, News::SignedIn(end));
            if good && keep {
                keychain::save(&name, &password);
            }
        });
    }

    /// Sends news of this round.
    fn teller(&self) -> impl Fn(News) + Send + 'static + use<> {
        let (send, round) = (self.send.clone(), self.round);
        move |news| send(round, news)
    }

    fn look(&self) {
        let (Some(look), tell) = (self.world.newest.clone(), self.send.clone()) else { return };
        thread::spawn(move || tell(ALWAYS, News::Newest(look())));
    }

    fn fetch_app(&self, file: Download) {
        let (Some(app), tell) = (self.world.renew.clone(), self.send.clone()) else { return };
        thread::spawn(move || {
            let at = tell.clone();
            let end = app.fetch(&file, Box::new(move |progress| at(ALWAYS, News::FetchingApp(progress.share()))));
            tell(ALWAYS, News::AppFetched(end.map_err(|problem| problem.to_string())));
        });
    }

    fn replace_app(&self, file: PathBuf) {
        let (Some(app), tell) = (self.world.renew.clone(), self.send.clone()) else { return };
        thread::spawn(move || {
            let end = app.replace(&file).inspect_err(|why| log::error!("cannot put the new version in place: {why}"));
            tell(ALWAYS, News::AppReplaced(end.map_err(|why| why.to_string())));
        });
    }

    fn make(&mut self, drive: &Drive, image: Download) {
        *held(&self.shared.card) = None;
        let tell = self.teller();
        self.job = Some(self.world.maker.make(drive, image, move |event| match event {
            Event::Progress(progress) => tell(News::Making(progress)),
            Event::Finished(end) => tell(News::Made(end.map(|card| card.drive().clone()))),
        }));
    }

    fn update(&mut self, update: Download) {
        let tell = self.teller();
        let card = held(&self.shared.card).as_ref().map(|(card, _)| card.clone());
        let Some(card) = card else {
            return tell(News::Updated(Err(Problem::CardGone)));
        };
        self.job = Some(self.world.maker.update(&card, update, move |event| match event {
            Event::Progress(progress) => tell(News::Making(progress)),
            Event::Finished(end) => tell(News::Updated(end.map(|_| ()))),
        }));
    }

    fn open(&mut self, drive: Drive) {
        self.round += 1;
        self.cancel = Cancel::new();
        // The app may have been open for days.
        self.look();
        let (world, shared, cancel, tell) =
            (self.world.clone(), self.shared.clone(), self.cancel.clone(), self.teller());
        thread::spawn(move || {
            let card = match world.maker.card(&drive) {
                Ok(card) => card,
                Err(problem) => return tell(News::Opened(Err(CannotOpen::Maker(problem)))),
            };
            let outfit = match (world.open)(card.games_drive()) {
                Ok(outfit) => outfit,
                Err(problem) => {
                    if let OpenProblem::Catalog(why) = &problem {
                        log::error!("the catalog cannot be used: {why}");
                    }
                    return tell(News::Opened(Err(CannotOpen::Outfit(problem))));
                }
            };
            *held(&shared.card) = Some((card.clone(), outfit.clone()));
            tell(News::Opened(Ok(Opened { space: outfit.space().ok(), version: card.version() })));
            let mut end = outfit.scan(&cancel, &mut |step| tell(News::Scanning(step, outfit.shelf())));
            let lacking = end.as_ref().is_ok_and(lacks_art) && !cancel.is_cancelled();
            if lacking && world.newer_games.as_ref().is_some_and(|look| look()) {
                match (world.open)(card.games_drive()) {
                    Ok(again) => {
                        let mut open = held(&shared.card);
                        // Meanwhile it may be gone, or another one may be open.
                        if open.as_ref().is_some_and(|(_, now)| Arc::ptr_eq(now, &outfit)) {
                            *open = Some((card, again.clone()));
                            drop(open);
                            end = again.scan(&cancel, &mut |_| {});
                        }
                    }
                    Err(why) => log::warn!("the SD card stays with the older list of games: {why:?}"),
                }
            }
            tell(News::Scanned(end));
        });
    }

    fn outfit(&self) -> Option<Arc<dyn Outfit>> {
        held(&self.shared.card).as_ref().map(|(_, outfit)| outfit.clone())
    }

    fn add(&mut self, files: Vec<PathBuf>) {
        let Some(outfit) = self.outfit() else { return };
        self.adding = Cancel::new();
        let (tell, shared, cancel) = (self.teller(), self.shared.clone(), self.adding.clone());
        thread::spawn(move || {
            let report = outfit.add(&files, &cancel, &mut |step| {
                let _turn = held(&shared.shelf);
                let shelf = matches!(step, AddStep::Added(_)).then(|| outfit.shelf());
                tell(News::Adding(step, shelf));
            });
            let _turn = held(&shared.shelf);
            tell(News::Added(report, outfit.shelf(), outfit.space().ok()));
        });
    }

    fn remove(&mut self, games: Vec<GameKey>) {
        let Some(outfit) = self.outfit() else { return };
        self.cancel = Cancel::new();
        let (tell, shared, cancel) = (self.teller(), self.shared.clone(), self.cancel.clone());
        let leaving = std::mem::take(&mut self.leaving);
        thread::spawn(move || {
            // A video that is still open would keep its room, and on Windows its name too.
            leaving.into_iter().for_each(|reader| drop(reader.join()));
            let report = outfit.remove(&games, &cancel, &mut |step| tell(News::Removing(step)));
            let _turn = held(&shared.shelf);
            tell(News::Removed(report, outfit.shelf(), outfit.space().ok()));
        });
    }

    fn art(&mut self) {
        let Some(outfit) = self.outfit() else { return };
        self.cancel = Cancel::new();
        let (tell, shared, cancel) = (self.teller(), self.shared.clone(), self.cancel.clone());
        let login = held(&shared.login).clone();
        thread::spawn(move || {
            let report = outfit.fetch_art(login.as_ref(), &cancel, &mut |step| {
                let _turn = held(&shared.shelf);
                let shelf = matches!(step, ArtStep::Got { .. } | ArtStep::GameDone { .. }).then(|| outfit.shelf());
                tell(News::Art(step, shelf));
            });
            for (game, why) in &report.without {
                log::warn!("{game}: {why}");
            }
            for why in report.stopped.iter().filter(|why| **why != Stopped::Cancelled) {
                log::warn!("the art stopped: {why}");
            }
            let _turn = held(&shared.shelf);
            tell(News::ArtDone(report, outfit.shelf(), outfit.space().ok()));
        });
    }
}

/// Whether a newer list of games could help: a game has no art to look for, or not all of it is there.
fn lacks_art(shelf: &Shelf) -> bool {
    shelf.games.iter().any(|game| game.art.of == 0 || game.art.have < game.art.of)
}

/// News that is about no SD card in particular.
const ALWAYS: u64 = 0;
