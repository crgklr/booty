//! The one thing the door holds: catalog, owner's data and shelf together.

use crate::{
    catalog::{Catalog, CatalogError, ClipPart, CropEntry, CropUse, Entry, Media, MediaKind, SplashEntry},
    folder::{self, Found, ScanError, ScanReport, ScanStep},
    model::{
        Clip, Colors, Credit, Filter, Game, GameFile, GameKey, GamePage, Image, Needs, Picture, SystemShelf, Takes,
    },
    names,
    owner::{Cabinet, Contents, FileFacts, Owner, OwnerError, OwnerHealth, Play, PlayId, PlayResult},
    reader::{Damage, FileTakes, ReadInside},
};
use booty_proto::{Options, Region, System};
use booty_rom::OwnSetting;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock},
    thread::{self, JoinHandle},
    time::Duration,
};

/// What [`Library::recognize`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Recognized {
    pub key: GameKey,
    pub title: String,
    /// `None` for a file the catalog does not know and that does not say it is for the NAOMI or its relatives.
    pub system: Option<System>,
    pub damage: Option<Damage>,
}

/// Where everything is. See "Places" in ARCHITECTURE.md.
#[derive(Debug, Clone)]
pub struct Places {
    pub catalog: PathBuf,
    pub media: PathBuf,
    pub games: PathBuf,
    pub data: PathBuf,
}

impl Places {
    /// The `BOOTY_` variables, or the places on the Pi.
    pub fn from_env() -> Self {
        let place = |name, pi: &str| env::var_os(name).map_or_else(|| pi.into(), PathBuf::from);
        Self {
            catalog: place("BOOTY_CATALOG", "/opt/booty/booty.db"),
            media: place("BOOTY_MEDIA", "/games/Art"),
            games: place("BOOTY_GAMES", "/games/Games"),
            data: place("BOOTY_DATA", "/data"),
        }
    }
}

pub struct Library {
    pub(crate) places: Places,
    pub(crate) catalog: Catalog,
    health: OwnerHealth,
    owner: Mutex<Owned>,
    /// Replaced whole by each scan, so a reader never sees half of one.
    shelf: RwLock<Arc<Vec<Installed>>>,
    scanning: Mutex<()>,
}

struct Owned {
    data: Owner,
    /// In the owner's order, with games that are not installed.
    favorites: Vec<GameKey>,
}

struct Installed {
    game: Game,
    sort_title: String,
    files: Vec<GameFile>,
}

type Known = Vec<(Found, FileFacts)>;

impl Library {
    /// Only a missing or unusable catalog is an error. For the owner's data, see [`Library::owner_health`].
    /// The shelf is empty until the first scan.
    pub fn open(places: Places) -> Result<Self, CatalogError> {
        let catalog = Catalog::open(&places.catalog)?;
        let (data, health) = Owner::open(&places.data);
        let favorites = data.favorites().unwrap_or_else(|error| {
            log::error!("favorites: {error}");
            Vec::new()
        });
        Ok(Self {
            places,
            catalog,
            health,
            owner: Mutex::new(Owned { data, favorites }),
            shelf: RwLock::default(),
            scanning: Mutex::new(()),
        })
    }

    pub fn owner_health(&self) -> &OwnerHealth {
        &self.health
    }

    // ---- the Games folder

    /// Looks through the Games folder and updates the shelf. Unchanged files are not opened again.
    /// The shelf is replaced before [`ScanStep::Ready`], and once more if fingerprints changed anything.
    /// If the folder cannot be read the shelf stays as it was.
    pub fn scan(&self, reader: &dyn ReadInside, mut step: impl FnMut(ScanStep)) -> Result<ScanReport, ScanError> {
        let _one_at_a_time = self.scanning.lock().unwrap_or_else(PoisonError::into_inner);
        let (found, skipped) = folder::list(&self.places.games)?;
        let mut remembered = self.owner().data.files().unwrap_or_else(|error| {
            log::warn!("every file will be read again: {error}");
            HashMap::new()
        });
        let new = found.iter().filter(|f| !remembered.get(&f.name).is_some_and(|r| f.same_as(r))).count();
        let (mut known, mut fresh, mut done) = (Known::new(), Vec::new(), 0);
        for file in found {
            let facts = match remembered.remove(&file.name).filter(|r| file.same_as(r)) {
                Some(facts) => facts,
                None => {
                    step(ScanStep::Reading { done, of: new });
                    let (facts, keep) = folder::read(&file, reader);
                    if keep {
                        fresh.push(known.len());
                    }
                    done += 1;
                    facts
                }
            };
            known.push((file, facts));
        }
        // What is left was in the folder last time and is not now, or could not be read this time.
        self.remember(fresh.iter().map(|&n| &known[n]), remembered.keys());
        self.put_on_shelf(&known);
        step(ScanStep::Ready);

        let unsure: Vec<usize> = (0..known.len())
            .filter(|&n| folder::identify(&self.catalog, &known[n].0, &known[n].1).1.needs_fingerprint)
            .collect();
        for (done, &n) in unsure.iter().enumerate() {
            step(ScanStep::Fingerprints { done, of: unsure.len() });
            match folder::fingerprint(&known[n].0.path) {
                Ok(sha1) => {
                    known[n].1.sha1 = Some(sha1);
                    self.remember([&known[n]], []);
                }
                Err(error) => log::warn!("{}: {error}", known[n].0.path.display()),
            }
        }
        if !unsure.is_empty() {
            self.put_on_shelf(&known);
        }
        Ok(self.report(&known, skipped))
    }

    /// Which game one file anywhere on this computer is, by the rules of a scan, as if it had this filename.
    /// Nothing is remembered and the shelf stays as it is. May take a fingerprint of the whole file.
    pub fn recognize(&self, path: &Path, filename: &str, reader: &dyn ReadInside) -> Result<Recognized, io::Error> {
        let file = Found::alone(path, filename)?;
        let (mut facts, keep) = folder::read(&file, reader);
        if !keep {
            return Err(io::Error::other("the file could not be read"));
        }
        if folder::identify(&self.catalog, &file, &facts).1.needs_fingerprint {
            facts.sha1 = Some(folder::fingerprint(path)?);
        }
        let (key, _) = folder::identify(&self.catalog, &file, &facts);
        let (system, damage) = match facts.contents {
            Contents::Sound(inside) => (inside.system, None),
            Contents::Damaged(damage) => (None, Some(damage)),
        };
        let (title, system) = match &key {
            GameKey::Catalog(id) => (self.catalog.games[id].title.clone(), Some(self.catalog.games[id].system)),
            GameKey::File(name) => (folder::title_of(name), system),
        };
        Ok(Recognized { key, title, system, damage })
    }

    /// [`Library::scan`] on its own thread. `done` gets the result there.
    pub fn scan_in_background(
        self: &Arc<Self>,
        reader: Arc<dyn ReadInside>,
        step: impl FnMut(ScanStep) + Send + 'static,
        done: impl FnOnce(Result<ScanReport, ScanError>) + Send + 'static,
    ) -> io::Result<JoinHandle<()>> {
        let library = Arc::clone(self);
        thread::Builder::new().name("scan".into()).spawn(move || done(library.scan(&*reader, step)))
    }

    fn remember<'a>(
        &self,
        changed: impl IntoIterator<Item = &'a (Found, FileFacts)>,
        gone: impl IntoIterator<Item = &'a String>,
    ) {
        let changed = changed.into_iter().map(|(file, facts)| (&file.name, facts));
        if let Err(error) = self.owner().data.remember_files(changed, gone) {
            log::warn!("files will be read again next time: {error}");
        }
    }

    fn put_on_shelf(&self, known: &Known) {
        let mut games: BTreeMap<GameKey, (Option<System>, Vec<GameFile>)> = BTreeMap::new();
        for ((file, facts), (key, by)) in known.iter().zip(folder::identify_all(&self.catalog, known)) {
            let (system, damage, takes, serial) = match &facts.contents {
                Contents::Sound(inside) => (inside.system, None, inside.takes, inside.serial.clone()),
                Contents::Damaged(damage) => (None, Some(damage.clone()), FileTakes::default(), None),
            };
            let (game_system, files) = games.entry(key).or_default();
            *game_system = game_system.or(system);
            files.push(GameFile { path: file.path.clone(), size: file.size, matched_by: by, damage, takes, serial });
        }
        let mut shelf: Vec<Installed> = games
            .into_iter()
            .map(|(key, (system, mut files))| {
                // A sound file before a damaged one, then the surest match. Ties keep filename order, so the choice never wanders.
                files.sort_by_key(|f| (f.damage.is_some(), f.matched_by));
                let damaged = files[0].damage.is_some();
                match &key {
                    GameKey::Catalog(id) => self.known_game(&key, &self.catalog.games[id], damaged, files),
                    GameKey::File(name) => self.unknown_game(&key, name, system, damaged, files),
                }
            })
            .collect();
        shelf.sort_by(|a, b| (&a.sort_title, &a.game.key).cmp(&(&b.sort_title, &b.game.key)));
        *self.shelf.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(shelf);
    }

    fn known_game(&self, key: &GameKey, entry: &Entry, damaged: bool, files: Vec<GameFile>) -> Installed {
        let picture = |used_for| entry.crops.iter().find(|c| c.used_for == used_for).and_then(|c| self.picture(c));
        let game = Game {
            key: key.clone(),
            title: entry.title.clone(),
            main_title: entry.main_title.clone(),
            rest_of_title: entry.rest_of_title.clone(),
            letter: letter(&entry.sort_title),
            system: Some(entry.system),
            genre: entry.genre.clone(),
            year: entry.year,
            developer: entry.developer.clone(),
            screen: entry.screen,
            colors: entry.colors,
            foot: picture(CropUse::Foot),
            square: picture(CropUse::Square),
            cover: picture(CropUse::Cover),
            still: entry.media.iter().filter(|m| m.kind == MediaKind::Screenshot).find_map(|m| self.image(m)),
            clip: entry.media.iter().filter(|m| m.kind == MediaKind::Gameplay).find_map(|m| self.clip(m)),
            favorite: false,
            damaged,
            special: entry.special,
        };
        Installed { game, sort_title: entry.sort_title.clone(), files }
    }

    fn unknown_game(
        &self,
        key: &GameKey,
        filename: &str,
        system: Option<System>,
        damaged: bool,
        files: Vec<GameFile>,
    ) -> Installed {
        let title = folder::title_of(filename);
        let sort_title = names::sort_title(&title);
        let colors = system.and_then(|s| self.catalog.system(s)).map_or(Colors::PLAIN, |s| s.colors);
        let game = Game {
            key: key.clone(),
            main_title: title.clone(),
            rest_of_title: String::new(),
            title,
            letter: letter(&sort_title),
            system,
            genre: None,
            year: None,
            developer: None,
            screen: None,
            colors,
            foot: None,
            square: None,
            cover: None,
            still: None,
            clip: None,
            favorite: false,
            damaged,
            special: false,
        };
        Installed { game, sort_title, files }
    }

    fn report(&self, known: &Known, skipped: Vec<String>) -> ScanReport {
        let shelf = self.shelf();
        let name = |file: &GameFile| {
            file.path.strip_prefix(&self.places.games).unwrap_or(&file.path).to_string_lossy().into_owned()
        };
        ScanReport {
            files: known.len(),
            games: shelf.len(),
            unknown: shelf
                .iter()
                .filter(|i| matches!(i.game.key, GameKey::File(_)))
                .flat_map(|i| i.files.iter().map(name))
                .collect(),
            damaged: shelf.iter().flat_map(|i| &i.files).filter_map(|f| Some((name(f), f.damage.clone()?))).collect(),
            twice: shelf
                .iter()
                .filter(|i| i.files.len() > 1)
                .map(|i| (i.game.title.clone(), i.files.iter().map(name).collect()))
                .collect(),
            skipped,
            leaning: folder::leaning(&self.catalog, known),
        }
    }

    // ---- what is installed

    /// Systems with at least one installed game, in Booty's order.
    pub fn systems(&self) -> Vec<SystemShelf> {
        let shelf = self.shelf();
        let shelves = self.catalog.systems.iter().filter_map(|entry| {
            let games: Vec<&Game> = shelf.iter().map(|i| &i.game).filter(|g| g.system == Some(entry.system)).collect();
            let years = || games.iter().filter_map(|g| g.year);
            (!games.is_empty()).then(|| SystemShelf {
                system: entry.system,
                slug: entry.slug.clone(),
                name: entry.name.clone(),
                description: entry.description.clone(),
                colors: entry.colors,
                foot: entry.foot,
                square: entry.square,
                games: games.len(),
                years: years().min().zip(years().max()),
            })
        });
        shelves.collect()
    }

    /// Installed games in shelf order.
    pub fn games(&self, filter: &Filter) -> Vec<Game> {
        let shelf = self.shelf();
        let owned = self.owner();
        let games = shelf.iter().map(|i| &i.game).filter(|g| {
            filter.system.is_none_or(|system| g.system == Some(system))
                && filter.letter.is_none_or(|letter| g.letter == letter)
                && (filter.genre.is_none() || g.genre == filter.genre)
                && (!filter.favorites_only || owned.favorites.contains(&g.key))
        });
        games.map(|g| owned.mark(g)).collect()
    }

    /// Genres among the installed games of one system, or of all, with how many games each has. Largest first.
    pub fn genres(&self, system: Option<System>) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for installed in self.shelf().iter().filter(|i| system.is_none_or(|s| i.game.system == Some(s))) {
            if let Some(genre) = &installed.game.genre {
                *counts.entry(genre.clone()).or_default() += 1;
            }
        }
        let mut genres: Vec<_> = counts.into_iter().collect();
        genres.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        genres
    }

    /// `None` when the game is not installed. `region` is what the cabinet is set to: some settings depend on it.
    pub fn page(&self, key: &GameKey, region: Region) -> Result<Option<GamePage>, OwnerError> {
        let shelf = self.shelf();
        let Some(installed) = shelf.iter().find(|i| i.game.key == *key) else { return Ok(None) };
        let options = self.options(key)?;
        let takes = installed.files[0].takes;
        let owned = self.owner();
        let mut page = GamePage {
            game: owned.mark(&installed.game),
            files: installed.files.clone(),
            takes: Takes {
                unlock: takes.unlock,
                free_play: takes.free_play,
                mute_attract: takes.mute_attract,
                settings: self.own_settings(key, &options, region),
            },
            options,
            plays: owned.data.play_count(key)?,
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
        };
        if let GameKey::Catalog(id) = key {
            let entry = &self.catalog.games[id];
            let images = |kind| entry.media.iter().filter(move |m| m.kind == kind).filter_map(|m| self.image(m));
            page.version = entry.version.clone();
            page.version_of = entry.version_of.map(GameKey::Catalog);
            page.needs = entry.needs.clone();
            page.publisher = entry.publisher.clone();
            page.players = entry.players;
            page.play_style = entry.play_style.clone();
            page.highlight = entry.highlight.clone();
            page.modes = entry.modes.clone();
            page.release_date = entry.release_date.clone();
            page.description = entry.description.clone();
            page.logo = images(MediaKind::Logo).next();
            page.marquee = images(MediaKind::Marquee).next();
            page.flyer = images(MediaKind::Flyer).next();
            page.title_screen = images(MediaKind::Title).next();
            page.gallery = images(MediaKind::Screenshot).chain(images(MediaKind::Artwork)).collect();
        }
        Ok(Some(page))
    }

    /// An installed game picked at random. Every game comes up once before any comes up again. Damaged games are left out.
    pub fn random(&self, filter: &Filter) -> Result<Option<Game>, OwnerError> {
        let mut games = self.games(filter);
        games.retain(|g| !g.damaged);
        let keys: Vec<GameKey> = games.iter().map(|g| g.key.clone()).collect();
        let picked = self.owner().data.pick(&keys)?;
        Ok(picked.and_then(|key| games.into_iter().find(|g| g.key == key)))
    }

    /// Up to `most` pictures of installed games for the logo at the start, in the order to flip through them: the design's
    /// own first, and the brightness never jumps. Each picture once, though two versions of a game may share it.
    pub fn splash(&self, most: usize) -> Vec<Picture> {
        let installed: HashSet<i64> = self
            .shelf()
            .iter()
            .filter_map(|i| if let GameKey::Catalog(id) = i.game.key { Some(id) } else { None })
            .collect();
        let mut seen = HashSet::new();
        let entries = self.catalog.splash.iter().filter(|s| installed.contains(&s.game) && seen.insert(&s.path));
        let picture = |s: &SplashEntry| {
            let image = Image { path: self.there(&s.path)?, width: s.width, height: s.height };
            Some(Picture { image, crop: s.crop })
        };
        entries.filter_map(picture).take(most).collect()
    }

    /// Who gave the text, facts, pictures, video and tools, most important first.
    pub fn credits(&self) -> Vec<Credit> {
        self.catalog.credits.clone()
    }

    // ---- favorites

    /// Installed favorites in the owner's order.
    pub fn favorites(&self) -> Vec<Game> {
        let shelf = self.shelf();
        let owned = self.owner();
        let installed = owned.favorites.iter().filter_map(|key| shelf.iter().find(|i| i.game.key == *key));
        installed.map(|i| owned.mark(&i.game)).collect()
    }

    /// Adds at the end, or removes.
    pub fn set_favorite(&self, key: &GameKey, favorite: bool) -> Result<(), OwnerError> {
        self.owner().change_favorites(|favorites| {
            if !favorite {
                favorites.retain(|k| k != key);
            } else if !favorites.contains(key) {
                favorites.push(key.clone());
            }
        })
    }

    /// Moves a favorite to just before another, or to the end. Favorites that are not installed keep their places among the rest.
    pub fn move_favorite(&self, key: &GameKey, before: Option<&GameKey>) -> Result<(), OwnerError> {
        self.owner().change_favorites(|favorites| {
            if !favorites.contains(key) || before == Some(key) {
                return;
            }
            favorites.retain(|k| k != key);
            let to = before.and_then(|before| favorites.iter().position(|k| k == before)).unwrap_or(favorites.len());
            favorites.insert(to, key.clone());
        })
    }

    // ---- options, history, cabinets, settings

    /// The game's own settings to offer once `options` are chosen. One choice can open or close another, so ask again
    /// after each. A choice goes into [`Options::settings`]. One that is not possible any more counts as the default,
    /// here and when the game is sent, and comes back into force when it is possible again.
    pub fn own_settings(&self, key: &GameKey, options: &Options, region: Region) -> Vec<OwnSetting> {
        let shelf = self.shelf();
        let file = shelf.iter().find(|i| i.game.key == *key).map(|i| &i.files[0]);
        let Some(file) = file else { return Vec::new() };
        let Some(serial) = file.serial.as_ref().and_then(|s| s.as_bytes().try_into().ok()) else { return Vec::new() };
        // Both crates list the regions as the cabinet numbers them.
        let region = booty_rom::header::Region::ALL[region as usize];
        let mut settings = booty_rom::own_settings(serial, file.size, region, &options.settings);
        if !file.takes.settings {
            settings.retain(|setting| setting.name == booty_rom::REGION);
        }
        settings
    }

    /// The game's options. Until the owner changes them, unlock is on, or whatever the setting `auto_unlock` says, and
    /// so is free play, or whatever [`FREE_PLAY`] says.
    /// Nothing is on that the file cannot be given: the service would refuse to send it.
    pub fn options(&self, key: &GameKey) -> Result<Options, OwnerError> {
        let takes = self.takes(key);
        let owned = self.owner();
        let mut options = Options { unlock: owned.unlocks()?, free_play: owned.free_play()?, ..Options::default() };
        for (name, value) in owned.data.options(key)? {
            match name.as_str() {
                "unlock" => options.unlock = value == ON,
                "free_play" => options.free_play = value == ON,
                "mute_attract" => options.mute_attract = value == ON,
                _ => {
                    if let Some(setting) = name.strip_prefix(SETTING) {
                        options.settings.insert(setting.to_string(), value);
                    }
                }
            }
        }
        options.unlock &= takes.unlock;
        options.free_play &= takes.free_play;
        options.mute_attract &= takes.mute_attract;
        if !takes.settings {
            // The region is not one of those written to the cabinet.
            options.settings.retain(|name, _| name == booty_rom::REGION);
        }
        Ok(options)
    }

    pub fn set_options(&self, key: &GameKey, options: &Options) -> Result<(), OwnerError> {
        let takes = self.takes(key);
        let mut owned = self.owner();
        let mut rows: BTreeMap<String, String> =
            options.settings.iter().map(|(name, value)| (format!("{SETTING}{name}"), value.clone())).collect();
        let switches = [
            ("unlock", takes.unlock, options.unlock, owned.unlocks()?),
            ("free_play", takes.free_play, options.free_play, owned.free_play()?),
            ("mute_attract", takes.mute_attract, options.mute_attract, false),
        ];
        for (name, can, value, usual) in switches {
            // Says nothing about what the file cannot be given. Another file or a newer Booty may change that.
            if can && value != usual {
                rows.insert(name.into(), if value { ON } else { OFF }.into());
            }
        }
        owned.data.save_options(key, &rows)
    }

    /// Records that a send has begun. Give the result to [`Library::finish_play`].
    pub fn start_play(&self, key: &GameKey, cabinet: Option<i64>) -> Result<PlayId, OwnerError> {
        self.owner().data.start_play(key, cabinet)
    }

    pub fn finish_play(&self, id: PlayId, result: PlayResult, bytes_per_second: Option<u64>) -> Result<(), OwnerError> {
        self.owner().data.finish_play(id, result, bytes_per_second)
    }

    /// Every send, newest first, with games that are no longer installed.
    pub fn history(&self, most: usize) -> Result<Vec<Play>, OwnerError> {
        self.owner().data.plays(most)
    }

    /// Installed games that have been played, last played first, each once.
    pub fn recent(&self, most: usize) -> Result<Vec<Game>, OwnerError> {
        let shelf = self.shelf();
        let owned = self.owner();
        let keys = owned.data.recent()?;
        let installed = keys.iter().filter_map(|key| shelf.iter().find(|i| i.game.key == *key));
        Ok(installed.take(most).map(|i| owned.mark(&i.game)).collect())
    }

    pub fn cabinets(&self) -> Result<Vec<Cabinet>, OwnerError> {
        self.owner().data.cabinets()
    }

    /// Adds a cabinet with no `id`, or changes the one with that `id`. Returns the `id`.
    pub fn save_cabinet(&self, cabinet: &Cabinet) -> Result<i64, OwnerError> {
        self.owner().data.save_cabinet(cabinet)
    }

    pub fn remove_cabinet(&self, id: i64) -> Result<(), OwnerError> {
        self.owner().data.remove_cabinet(id)
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>, OwnerError> {
        self.owner().data.setting(name)
    }

    pub fn set_setting(&self, name: &str, value: &str) -> Result<(), OwnerError> {
        self.owner().data.save_setting(name, value)
    }

    // ---- inside

    /// What the file to send can be given. Not to be called while holding [`Library::owner`].
    fn takes(&self, key: &GameKey) -> FileTakes {
        self.shelf().iter().find(|i| i.game.key == *key).map_or(FileTakes::default(), |i| i.files[0].takes)
    }

    /// A panic elsewhere while holding this cannot leave it half changed: every change is one transaction.
    fn owner(&self) -> MutexGuard<'_, Owned> {
        self.owner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn shelf(&self) -> Arc<Vec<Installed>> {
        self.shelf.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn there(&self, path: &Path) -> Option<PathBuf> {
        Some(self.places.media.join(path)).filter(|p| p.is_file())
    }

    fn image(&self, media: &Media) -> Option<Image> {
        Some(Image { path: self.there(&media.path)?, width: media.width, height: media.height })
    }

    fn picture(&self, crop: &CropEntry) -> Option<Picture> {
        let image = Image { path: self.there(&crop.path)?, width: crop.width, height: crop.height };
        Some(Picture { image, crop: crop.crop })
    }

    fn clip(&self, media: &Media) -> Option<Clip> {
        let path = self.there(&media.path)?;
        let seconds = media.seconds.unwrap_or(0.0);
        let (start, end, poster) = match &media.part {
            Some(ClipPart { start, end, poster: (poster, width, height) }) => {
                let image = |path| Image { path, width: *width, height: *height };
                (*start, *end, self.there(poster).map(image))
            }
            None => (Duration::ZERO, Duration::try_from_secs_f32(seconds).unwrap_or_default(), None),
        };
        Some(Clip { path, width: media.width, height: media.height, seconds, start, end, poster })
    }
}

const SETTING: &str = "setting.";
const ON: &str = "1";
/// The setting for free play in every game that is not set otherwise.
pub const FREE_PLAY: &str = "free_play";
const OFF: &str = "0";

impl Owned {
    fn mark(&self, game: &Game) -> Game {
        Game { favorite: self.favorites.contains(&game.key), ..game.clone() }
    }

    fn unlocks(&self) -> Result<bool, OwnerError> {
        Ok(self.data.setting("auto_unlock")?.is_none_or(|value| value == ON))
    }

    fn free_play(&self) -> Result<bool, OwnerError> {
        Ok(self.data.setting(FREE_PLAY)?.is_none_or(|value| value == ON))
    }

    /// Saved first, then shown: what is on screen is never ahead of what is kept.
    fn change_favorites(&mut self, change: impl FnOnce(&mut Vec<GameKey>)) -> Result<(), OwnerError> {
        let mut favorites = self.favorites.clone();
        change(&mut favorites);
        self.data.save_favorites(&favorites)?;
        self.favorites = favorites;
        Ok(())
    }
}

fn letter(sort_title: &str) -> char {
    sort_title.chars().next().filter(char::is_ascii_alphabetic).map_or('1', |c| c.to_ascii_uppercase())
}
