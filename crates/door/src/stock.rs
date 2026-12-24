//! What is on the shelf now: a copy of the library's answers that the screens can read without waiting.
//!
//! [`Store`] owns the library on a thread of its own. Every change goes there, and a fresh [`Stock`] comes back.

use booty_library::{
    Credit, Filter, Game, GameKey, GamePage, Image, Library, OwnerError, Picture, ReadInside, ScanStep, System,
    SystemShelf,
};
use booty_proto::Region;
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stock {
    pub systems: Vec<SystemShelf>,
    /// Every installed game, in shelf order. The screens name a game by its position here.
    pub games: Vec<GamePage>,
    /// Positions of the favorites, in the owner's order.
    pub favorites: Vec<usize>,
    /// Pictures for the logo on the splash screen, in an order whose brightness never jumps.
    pub splash: Vec<Picture>,
    /// Who to thank, most important first.
    pub credits: Vec<Credit>,
    pub settings: Vec<(&'static str, String)>,
    /// The game played last.
    pub recent: Option<usize>,
    /// Bytes the games take, and bytes left on the card.
    pub space: (u64, u64),
}

/// The splash holds for 36 pictures, and each may come twice.
const SPLASH: usize = 24;

/// The settings the door keeps with the owner's data.
pub const SETTINGS: [&str; 7] =
    ["brightness", "idle_after", "dim_after", "off_after", "monitor", "set_up", booty_library::FREE_PLAY];

impl Stock {
    fn read(library: &Library, region: Region) -> Result<Self, OwnerError> {
        let mut games = Vec::new();
        for game in library.games(&Filter::default()) {
            games.extend(library.page(&game.key, region)?);
        }
        let mut stock = Self { systems: library.systems(), games, ..Self::default() };
        stock.favorites = library.favorites().iter().filter_map(|g| stock.find(&g.key)).collect();
        stock.recent = library.recent(1)?.first().and_then(|g| stock.find(&g.key));
        let files = || stock.games.iter().flat_map(|page| &page.files);
        let free = files().next().and_then(|f| f.path.parent()).and_then(|folder| rustix::fs::statvfs(folder).ok());
        stock.space = (files().map(|f| f.size).sum(), free.map_or(0, |f| f.f_bavail * f.f_frsize));
        for name in SETTINGS {
            if let Some(value) = library.setting(name)? {
                stock.settings.push((name, value));
            }
        }
        stock.splash = library.splash(SPLASH);
        stock.credits = library.credits();
        Ok(stock)
    }

    /// All of it fits on one wall of covers.
    pub fn is_small(&self) -> bool {
        self.games.len() <= 15
    }

    pub fn game(&self, n: usize) -> Option<&Game> {
        self.games.get(n).map(|page| &page.game)
    }

    pub fn find(&self, key: &GameKey) -> Option<usize> {
        self.games.iter().position(|page| page.game.key == *key)
    }

    /// The installed game the cabinet service is talking about.
    pub fn find_sent(&self, game: &booty_proto::Game) -> Option<usize> {
        let same_file = || self.games.iter().position(|page| page.files.iter().any(|f| f.path == game.file));
        game.id.and_then(|id| self.find(&GameKey::Catalog(id))).or_else(same_file)
    }

    pub fn system(&self, system: Option<System>) -> Option<&SystemShelf> {
        self.systems.iter().find(|s| Some(s.system) == system)
    }

    /// Positions of the games in a set: favorites in the owner's order, the rest in shelf order.
    pub fn members(&self, set: &Filter) -> Vec<usize> {
        let holds = |n: &usize| {
            self.game(*n).is_some_and(|g| {
                (set.system.is_none() || g.system == set.system) && (set.genre.is_none() || g.genre == set.genre)
            })
        };
        if set.favorites_only {
            self.favorites.iter().copied().filter(holds).collect()
        } else {
            (0..self.games.len()).filter(holds).collect()
        }
    }

    /// The kinds of games in a system, or in all of them, largest first.
    pub fn kinds(&self, system: Option<System>) -> Vec<(String, usize)> {
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for n in self.members(&Filter { system, ..Filter::default() }) {
            let Some(genre) = self.game(n).and_then(|g| g.genre.as_ref()) else { continue };
            match kinds.iter_mut().find(|(name, _)| name == genre) {
                Some((_, count)) => *count += 1,
                None => kinds.push((genre.clone(), 1)),
            }
        }
        // "Other" says the least, so among equals it goes last.
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then((a.0 == "Other").cmp(&(b.0 == "Other"))).then(a.0.cmp(&b.0)));
        kinds
    }

    pub fn setting(&self, name: &str) -> Option<&str> {
        self.settings.iter().find(|(n, _)| *n == name).map(|(_, value)| value.as_str())
    }

    pub fn set(&mut self, name: &'static str, value: String) {
        self.settings.retain(|(n, _)| *n != name);
        self.settings.push((name, value));
    }

    pub fn like(&mut self, n: usize, on: bool) {
        self.favorites.retain(|&f| f != n);
        if on {
            self.favorites.push(n);
        }
        if let Some(page) = self.games.get_mut(n) {
            page.game.favorite = on;
        }
    }
}

/// A picture of the game being played, for where no clip runs.
pub fn still(page: &GamePage) -> Option<&Image> {
    page.game.still.as_ref()
}

type Tell = dyn Fn(&Arc<Library>) + Send + Sync;
type Job = Box<dyn FnOnce(&Arc<Library>) + Send>;

#[derive(Clone)]
pub struct Store {
    jobs: mpsc::Sender<Job>,
    /// What the cabinet is set to.
    region: Arc<Mutex<Region>>,
    /// The shelf has been handed on once. Before the first scan is done it would look empty.
    told: Arc<AtomicBool>,
    /// Reads the shelf again and hands it on.
    tell: Arc<Tell>,
}

impl Store {
    /// `ready` gets the shelf after the first scan and after every change, on the library's thread.
    pub fn open(
        library: impl FnOnce() -> anyhow::Result<Library> + Send + 'static,
        reader: Arc<dyn ReadInside>,
        ready: impl Fn(Stock) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let region = Arc::new(Mutex::new(Region::default()));
        let (ready, told) = (Arc::new(ready), Arc::new(AtomicBool::new(false)));
        let tell = {
            let (region, ready, told) = (region.clone(), ready.clone(), told.clone());
            Arc::new(move |library: &Arc<Library>| {
                told.store(true, Ordering::Relaxed);
                let region = *region.lock().unwrap_or_else(PoisonError::into_inner);
                match Stock::read(library, region) {
                    Ok(stock) => ready(stock),
                    Err(e) => log::error!("the shelf cannot be read: {e}"),
                }
            })
        };
        let store = Self { jobs, region, told, tell: tell.clone() };
        let scan = store.clone();
        thread::Builder::new().name("library".into()).spawn(move || {
            let library = match library() {
                Ok(library) => Arc::new(library),
                Err(e) => {
                    log::error!("the catalog cannot be read: {e:#}");
                    return ready(Stock::default());
                }
            };
            log::info!("the owner's data: {:?}", library.owner_health());
            let (step, done, failed) = (scan.clone(), scan, tell.clone());
            let started = library.scan_in_background(
                reader,
                {
                    let tell = tell.clone();
                    move |at| {
                        if at == ScanStep::Ready {
                            let tell = tell.clone();
                            step.job(move |library| tell(library));
                        }
                    }
                },
                move |result| {
                    match &result {
                        Ok(report) => log::info!("scan: {report:?}"),
                        Err(e) => log::error!("{e}"),
                    }
                    done.job(move |library| failed(library));
                },
            );
            if let Err(e) = started {
                log::error!("the Games folder cannot be read: {e}");
                tell(&library);
            }
            while let Ok(job) = inbox.recv() {
                job(&library);
            }
        })?;
        Ok(store)
    }

    fn job(&self, job: impl FnOnce(&Arc<Library>) + Send + 'static) {
        // The library's thread only ends when the catalog is unusable, and then there is nothing to change.
        let _ = self.jobs.send(Box::new(job));
    }

    /// The shelf is read again if this is news: some of a game's settings come with the region.
    pub fn set_region(&self, region: Region) {
        let old = std::mem::replace(&mut *self.region.lock().unwrap_or_else(PoisonError::into_inner), region);
        if old != region {
            self.read_again();
        }
    }

    fn read_again(&self) {
        let (told, tell) = (self.told.clone(), self.tell.clone());
        self.job(move |library| {
            if told.load(Ordering::Relaxed) {
                tell(library);
            }
        });
    }

    /// As [`Store::change`], for a change that games on the shelf show.
    pub fn change_games(&self, change: impl FnOnce(&Library) -> Result<(), OwnerError> + Send + 'static) {
        self.change(change);
        self.read_again();
    }

    /// Makes one change to the owner's data. The screens have already shown it, so only a failure is news.
    pub fn change(&self, change: impl FnOnce(&Library) -> Result<(), OwnerError> + Send + 'static) {
        self.job(move |library| {
            if let Err(e) = change(library) {
                log::error!("the owner's change was not kept: {e}");
            }
        });
    }

    /// Asks something that needs the disk. `answer` runs on the library's thread.
    pub fn ask<T>(
        &self,
        question: impl FnOnce(&Library) -> Result<T, OwnerError> + Send + 'static,
        answer: impl FnOnce(T) + Send + 'static,
    ) {
        self.job(move |library| match question(library) {
            Ok(found) => answer(found),
            Err(e) => log::error!("the owner's data cannot be read: {e}"),
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use booty_library::{Color, Colors, Needs, Options};

    pub fn game(id: i64, system: System, genre: &str) -> GamePage {
        let grey = Color::new(9, 9, 9);
        GamePage {
            game: Game {
                key: GameKey::Catalog(id),
                title: format!("Game {id}"),
                main_title: format!("Game {id}"),
                rest_of_title: String::new(),
                letter: 'G',
                system: Some(system),
                genre: Some(genre.into()),
                year: Some(2000),
                developer: None,
                screen: None,
                colors: Colors { field: grey, text: grey, accent: grey, accent_text: grey },
                foot: None,
                square: None,
                cover: None,
                still: None,
                clip: None,
                favorite: false,
                damaged: false,
                special: false,
            },
            version: None,
            version_of: None,
            needs: Needs::default(),
            publisher: None,
            players: None,
            play_style: None,
            highlight: None,
            modes: None,
            release_date: None,
            description: None,
            logo: None,
            marquee: None,
            flyer: None,
            title_screen: None,
            gallery: Vec::new(),
            files: Vec::new(),
            options: Options::default(),
            takes: booty_library::Takes::default(),
            plays: 0,
        }
    }

    pub fn stock() -> Stock {
        let games = vec![
            game(1, System::Naomi, "Other"),
            game(2, System::Atomiswave, "Fighting"),
            game(3, System::Naomi, "Fighting"),
        ];
        Stock { games, favorites: vec![2, 0], ..Stock::default() }
    }

    #[test]
    fn sets_keep_shelf_order_and_favorites_their_own() {
        let stock = stock();
        let naomi = Filter { system: Some(System::Naomi), ..Filter::default() };
        assert_eq!(stock.members(&Filter::default()), [0, 1, 2]);
        assert_eq!(stock.members(&naomi), [0, 2]);
        assert_eq!(stock.members(&Filter { favorites_only: true, ..Filter::default() }), [2, 0]);
        assert_eq!(stock.members(&Filter { genre: Some("Fighting".into()), ..naomi }), [2]);
    }

    #[test]
    fn kinds_are_counted_and_other_goes_last_among_equals() {
        let stock = stock();
        let kinds = |system| stock.kinds(system).into_iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>();
        assert_eq!(kinds(None), ["Fighting 2", "Other 1"]);
        assert_eq!(kinds(Some(System::Naomi)), ["Fighting 1", "Other 1"]);
    }

    #[test]
    fn a_new_favorite_goes_last() {
        let mut stock = stock();
        stock.like(1, true);
        stock.like(2, false);
        assert_eq!(stock.favorites, [0, 1]);
        assert!(stock.games[1].game.favorite && !stock.games[2].game.favorite);
    }
}
