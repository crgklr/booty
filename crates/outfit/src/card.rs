//! The real SD card.

use crate::{
    AddReport, AddStep, Added, ArtReport, ArtStep, ArtWanted, Cancel, CardGame, CardProblem, Dropped, GameArt, Login,
    OpenProblem, Outfit, Refused, RemoveReport, Removing, Shelf, Space, Stopped,
    drive::{self, Drive, PIECE},
    dropped::{self, Candidate, Place},
    fetch::{self, Fetching},
    screenscraper::ScreenScraper,
};
use booty_library::{Art, CatalogError, Filter, GameKey, Leaning, Library, Places, RomReader, ScanError, ScanStep};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// What the app brings.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The catalog that came with the app.
    pub catalog: PathBuf,
    /// A folder on this computer that Booty may keep notes in, so that the next scan is quick. It is made if it is not there.
    pub cache: PathBuf,
}

pub struct Card {
    drive: Drive,
    library: Library,
    /// By catalog number.
    art: HashMap<i64, Vec<Art>>,
    site: ScreenScraper,
    pictures: fetch::Pictures,
    shelf: Mutex<Shelf>,
    skipped: Mutex<Vec<String>>,
    leaning: Mutex<Vec<Leaning>>,
    /// Art that will not come. It is asked for again the next time the SD card is opened.
    given_up: Mutex<HashSet<PathBuf>>,
    /// Held while games are copied, and while art is fetched. Both can go on at once. Removing games takes both.
    adding: Mutex<()>,
    fetching: Mutex<()>,
    /// Held from a scan until the shelf shows it, so that an older look never replaces a newer one.
    looking: Mutex<()>,
    /// What the games on their way still need. Art leaves that much free.
    reserved: AtomicU64,
}

enum End {
    Refused(Refused),
    Stopped(Stopped),
}

impl From<CardProblem> for End {
    fn from(problem: CardProblem) -> Self {
        Self::Stopped(problem.into())
    }
}

impl Card {
    /// Opens the SD card whose BOOTY GAMES drive is at `folder`. Quick: it reads no games until [`Outfit::scan`].
    pub fn open(folder: &Path, setup: &Setup) -> Result<Self, OpenProblem> {
        Self::open_with(folder, setup, ScreenScraper::new(), fetch::Pictures::default())
    }

    pub(crate) fn open_with(
        folder: &Path,
        setup: &Setup,
        site: ScreenScraper,
        pictures: fetch::Pictures,
    ) -> Result<Self, OpenProblem> {
        let drive = Drive::at(folder).ok_or(OpenProblem::NotBooty)?;
        let bad = |error: CatalogError| OpenProblem::Catalog(error.to_string());
        let places = Places {
            catalog: setup.catalog.clone(),
            media: drive.art(),
            games: drive.games(),
            data: setup.cache.clone(),
        };
        if let Err(error) = fs::create_dir_all(&setup.cache) {
            log::warn!("every scan will read every game: {error}");
        }
        let library = Library::open(places).map_err(bad)?;
        let art = library.art().map_err(bad)?;
        Ok(Self {
            drive,
            library,
            art,
            site,
            pictures,
            shelf: Mutex::default(),
            skipped: Mutex::default(),
            leaning: Mutex::default(),
            given_up: Mutex::default(),
            adding: Mutex::default(),
            fetching: Mutex::default(),
            looking: Mutex::default(),
            reserved: AtomicU64::new(0),
        })
    }

    fn look(&self, step: &mut dyn FnMut(ScanStep)) -> Result<(), CardProblem> {
        let _turn = held(&self.looking);
        let report = self.library.scan(&RomReader, step).map_err(|ScanError(error)| self.drive.problem(&error))?;
        *held(&self.skipped) = report.skipped;
        *held(&self.leaning) = report.leaning;
        self.refresh();
        Ok(())
    }

    fn refresh(&self) {
        let given_up = held(&self.given_up).clone();
        let mut shelf = Shelf { skipped: held(&self.skipped).clone(), ..Shelf::default() };
        let mut counted = HashSet::new();
        for game in self.library.games(&Filter::default()) {
            // The region only matters for a game's own settings, which nobody sees here.
            let page = self.library.page(&game.key, booty_proto::Region::Japan).ok().flatten();
            let files = page.map(|page| page.files).unwrap_or_default();
            let mut art = GameArt::default();
            for (path, bytes, from_screenscraper) in self.art_of(&game.key).iter().flat_map(fetch::files) {
                let there = self.drive.art().join(path).is_file();
                art.of += 1;
                art.have += usize::from(there);
                if !there && !given_up.contains(path) && counted.insert(path.to_path_buf()) {
                    shelf.wanted.files += 1;
                    shelf.wanted.bytes += bytes;
                    shelf.wanted.from_screenscraper += usize::from(from_screenscraper);
                }
            }
            let clip = self.art_of(&game.key).iter().find(|a| a.clip.is_some());
            art.video = clip.map(|clip| self.drive.art().join(&clip.path).is_file());
            let picture = [&game.cover, &game.square, &game.foot].into_iter().flatten().map(|p| &p.image).next();
            art.picture = picture.or(game.still.as_ref()).map(|image| image.path.clone());
            let inside =
                |path: &Path| path.strip_prefix(self.drive.games()).unwrap_or(path).to_string_lossy().into_owned();
            shelf.games.push(CardGame {
                key: game.key.clone(),
                title: game.title.clone(),
                system: game.system,
                known: matches!(game.key, GameKey::Catalog(_)),
                damaged: game.damaged,
                files: files.iter().map(|f| inside(&f.path)).collect(),
                bytes: files.iter().map(|f| f.size).sum(),
                art,
                look: game,
            });
        }
        *held(&self.shelf) = shelf;
    }

    pub(crate) fn art_of(&self, key: &GameKey) -> &[Art] {
        match key {
            GameKey::Catalog(id) => self.art.get(id).map_or(&[], Vec::as_slice),
            GameKey::File(_) => &[],
        }
    }

    /// Ends what was cut short in Games by a quit or an SD card that came out: a copy, or the removal of a game. Not
    /// while anything is copied, and only after a look.
    fn tidy(&self) -> Result<(), CardProblem> {
        let there = self.shelf().games;
        for id in self.drive.half_removed() {
            self.delete_art(&GameKey::Catalog(id), &there)?;
        }
        self.drive.clear_leftovers(self.drive.games())
    }

    /// Deletes the art of a game that is gone, but not what one of `there` shows too.
    fn delete_art(&self, gone: &GameKey, there: &[CardGame]) -> Result<(), CardProblem> {
        let art = |key| self.art_of(key).iter().flat_map(fetch::files).map(|(path, ..)| path);
        let shown: HashSet<&Path> = there.iter().flat_map(|game| art(&game.key)).collect();
        art(gone)
            .filter(|path| !shown.contains(path))
            .try_for_each(|path| self.drive.delete(&self.drive.art().join(path)))
    }

    /// Some versions look the same inside, and the second of two is known only by the first being there too. Before that
    /// one goes, the second gets a filename that says what it is. Otherwise it would turn into the one that is gone, here
    /// and on the Pi.
    fn tell_apart(&self, going: &[GameKey]) -> Result<(), CardProblem> {
        let leaning = held(&self.leaning).clone();
        let mut renamed = false;
        for file in leaning.iter().filter(|f| !going.contains(&f.key) && f.others.iter().any(|g| going.contains(g))) {
            for name in &file.filenames {
                if self.drive.rename(&file.path, name)? {
                    log::info!("{} is {name} now", file.path.display());
                    renamed = true;
                    break;
                }
            }
        }
        if renamed { self.look(&mut |_| {}) } else { Ok(()) }
    }

    /// The game is off the shelf at once and whole. If the rest is cut short, `tidy` does it another time.
    fn remove_one(&self, game: &CardGame, others: &[CardGame]) -> Result<(), CardProblem> {
        let files: Vec<PathBuf> = game.files.iter().map(|file| self.drive.games().join(file)).collect();
        // A game that is not in the catalog has no number, and no art either.
        let id = if let GameKey::Catalog(id) = game.key { id } else { 0 };
        let aside = self.drive.set_aside(&files, id)?;
        self.delete_art(&game.key, others)?;
        aside.iter().try_for_each(|file| self.drive.delete(file))
    }

    /// One dropped file, from first look to its place in Games.
    fn add_one(&self, new: &Candidate, so_far: &mut Progress, cancel: &Cancel) -> Result<Added, End> {
        (so_far.step)(AddStep::Reading { file: new.from.clone(), done: so_far.done, of: so_far.of });
        let mut title = match &new.place {
            Place::File(path) => self.recognize(path, &new.filename, Refused::Unreadable)?,
            Place::InZip { .. } => booty_library::title_of(&new.filename),
        };
        if let Some(title) = self.already_there(new, cancel) {
            return Err(End::Refused(Refused::AlreadyThere { title }));
        }
        if cancel.is_cancelled() {
            return Err(End::Stopped(Stopped::Cancelled));
        }
        let free = self.drive.space()?.free;
        if new.size > free {
            return Err(End::Refused(Refused::TooBig { title, needs: new.size, free }));
        }
        let games = self.drive.games();
        let mut partial = self.drive.begin(&games)?;
        let copied = new.open(|from| copy(from, new, &title, &mut partial, so_far, cancel));
        copied.map_err(|_| End::Refused(Refused::Unreadable))??;
        (so_far.step)(AddStep::Checking { title: title.clone(), done: so_far.done, of: so_far.of });
        partial.settle()?;
        if let Place::InZip { .. } = new.place {
            title = self.recognize(partial.path(), &new.filename, Refused::Damaged { title: None })?;
        }
        let file = drive::free_name(&games, &drive::game_filename(&new.filename));
        partial.name(&games.join(&file))?;
        self.look(&mut |_| {})?;
        let shelf = held(&self.shelf);
        // It is there: the look just now saw it, or the SD card was pulled out in between.
        let game = shelf.games.iter().find(|game| game.files.contains(&file)).ok_or(CardProblem::Gone)?;
        log::info!("added {title} as {file}");
        Ok(Added {
            from: new.from.clone(),
            key: game.key.clone(),
            title: game.title.clone(),
            system: game.system,
            known: game.known,
            another_version: game.files.len() > 1,
            file,
        })
    }

    /// The title, or why this is not a game to add.
    fn recognize(&self, path: &Path, filename: &str, unreadable: Refused) -> Result<String, End> {
        let refuse = |_| End::Refused(unreadable.clone());
        let found = self.library.recognize(path, filename, &RomReader).map_err(refuse)?;
        let known = matches!(found.key, GameKey::Catalog(_));
        if found.damage.is_some() || (found.system.is_some() && dropped::is_cut_short(path).map_err(refuse)?) {
            return Err(End::Refused(Refused::Damaged { title: known.then_some(found.title) }));
        }
        if found.system.is_none() { Err(End::Refused(Refused::NotAGame)) } else { Ok(found.title) }
    }

    /// The title of the game that has this very file, whatever it is called there.
    fn already_there(&self, new: &Candidate, cancel: &Cancel) -> Option<String> {
        let shelf = held(&self.shelf).clone();
        let files = shelf.games.iter().flat_map(|game| game.files.iter().map(move |file| (game, file)));
        let mut alike = files.filter(|(_, file)| {
            let there = self.drive.games().join(file);
            fs::metadata(&there).is_ok_and(|m| m.len() == new.size)
                && File::open(&there).is_ok_and(|there| {
                    new.open(|from| drive::same(from, there, || !cancel.is_cancelled())).unwrap_or(false)
                })
        });
        alike.next().map(|(game, _)| game.title.clone())
    }
}

/// How far a whole drop has come.
struct Progress<'a> {
    step: &'a mut dyn FnMut(AddStep),
    done: usize,
    of: usize,
    /// Of the files before this one.
    written: u64,
    total: u64,
    reserved: &'a AtomicU64,
}

fn copy(
    from: &mut dyn std::io::Read,
    new: &Candidate,
    title: &str,
    into: &mut drive::Partial,
    so_far: &mut Progress,
    cancel: &Cancel,
) -> Result<(), End> {
    // A zip file says when its content is wrong, and only at the end of it.
    let bad = match new.place {
        Place::File(_) => Refused::Unreadable,
        Place::InZip { .. } => Refused::Damaged { title: None },
    };
    let mut piece = vec![0; PIECE];
    loop {
        if cancel.is_cancelled() {
            return Err(End::Stopped(Stopped::Cancelled));
        }
        let (written, total) = (so_far.written + into.written(), so_far.total);
        so_far.reserved.store(total.saturating_sub(written), Ordering::Relaxed);
        (so_far.step)(AddStep::Copying { title: title.into(), done: so_far.done, of: so_far.of, written, total });
        let mut from = &mut *from;
        let count = drive::fill(&mut from, &mut piece).map_err(|_| End::Refused(bad.clone()))?;
        if count == 0 {
            break;
        }
        into.write(&piece[..count])?;
        if into.written() > new.size {
            return Err(End::Refused(bad));
        }
    }
    if into.written() == new.size { Ok(()) } else { Err(End::Refused(bad)) }
}

impl Outfit for Card {
    fn folder(&self) -> &Path {
        self.drive.root()
    }

    fn shelf(&self) -> Shelf {
        held(&self.shelf).clone()
    }

    fn space(&self) -> Result<Space, CardProblem> {
        self.drive.space()
    }

    fn scan(&self, cancel: &Cancel, step: &mut dyn FnMut(ScanStep)) -> Result<Shelf, Stopped> {
        let _turns = (held(&self.adding), held(&self.fetching));
        if cancel.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        self.look(step)?;
        // On a locked SD card it stays, and harms nobody.
        if let Err(problem) = self.tidy() {
            log::warn!("leftovers stay: {problem:?}");
        }
        Ok(self.shelf())
    }

    fn add(&self, dropped: &[PathBuf], cancel: &Cancel, step: &mut dyn FnMut(AddStep)) -> AddReport {
        let _turn = held(&self.adding);
        let mut report = AddReport::default();
        // Room for the games, unless art is coming at this moment.
        if let Ok(_turn) = self.fetching.try_lock()
            && let Err(problem) = self.drive.clear_leftovers(self.drive.art())
        {
            report.stopped = Some(problem.into());
            return report;
        }
        // What is there has to be known, or a file could be added twice.
        if let Err(problem) = self.look(&mut |_| {}).and_then(|()| self.tidy()) {
            report.stopped = Some(problem.into());
            return report;
        }
        let mut found = Vec::new();
        for path in dropped {
            step(AddStep::Looking { found: found.len() });
            let (games, refused) = dropped::look(path, &|| !cancel.is_cancelled());
            found.extend(games);
            refused.iter().cloned().for_each(|refused| step(AddStep::Refused(refused)));
            report.refused.extend(refused);
        }
        step(AddStep::Found(found.iter().map(|new| booty_library::title_of(&new.filename)).collect()));
        let total = found.iter().map(|new| new.size).sum();
        let mut so_far = Progress { step, done: 0, of: found.len(), written: 0, total, reserved: &self.reserved };
        for new in &found {
            if cancel.is_cancelled() {
                report.stopped = Some(Stopped::Cancelled);
                break;
            }
            match self.add_one(new, &mut so_far, cancel) {
                Ok(added) => {
                    so_far.written += new.size;
                    (so_far.step)(AddStep::Added(added.clone()));
                    report.added.push(added);
                }
                Err(End::Refused(why)) => {
                    so_far.total -= new.size;
                    let refused = Dropped { from: new.from.clone(), why };
                    (so_far.step)(AddStep::Refused(refused.clone()));
                    report.refused.push(refused);
                }
                Err(End::Stopped(why)) => {
                    report.stopped = Some(why);
                    break;
                }
            }
            so_far.done += 1;
        }
        self.reserved.store(0, Ordering::Relaxed);
        if cancel.is_cancelled() {
            report.stopped = Some(Stopped::Cancelled);
        }
        report
    }

    fn remove(&self, games: &[GameKey], cancel: &Cancel, step: &mut dyn FnMut(Removing)) -> RemoveReport {
        let _turns = (held(&self.adding), held(&self.fetching));
        // The files may be others than when the shelf was looked at last.
        if let Err(problem) = self.look(&mut |_| {}).and_then(|()| self.tell_apart(games)) {
            return RemoveReport { stopped: Some(problem.into()), ..RemoveReport::default() };
        }
        let mut there = self.shelf().games;
        let mut stopped = None;
        for (done, key) in games.iter().enumerate() {
            let Some(n) = there.iter().position(|game| game.key == *key) else { continue };
            if cancel.is_cancelled() {
                stopped = Some(Stopped::Cancelled);
                break;
            }
            let game = there.remove(n);
            step(Removing { title: game.title.clone(), done, of: games.len() });
            if let Err(problem) = self.remove_one(&game, &there) {
                stopped = Some(problem.into());
                break;
            }
        }
        drive::sync(&self.drive.games());
        if let Err(problem) = self.look(&mut |_| {}) {
            stopped = Some(problem.into());
        }
        let left = self.shelf().games;
        let gone = games.iter().filter(|key| !left.iter().any(|game| game.key == **key));
        RemoveReport { removed: gone.cloned().collect(), stopped }
    }

    fn fetch_art(&self, login: Option<&Login>, cancel: &Cancel, step: &mut dyn FnMut(ArtStep)) -> ArtReport {
        let _turn = held(&self.fetching);
        if let Err(problem) = self.drive.clear_leftovers(self.drive.art()).and_then(|()| self.look(&mut |_| {})) {
            return ArtReport { stopped: vec![problem.into()], ..ArtReport::default() };
        }
        let games = self.shelf().games;
        let lacking = |path: &Path| !self.drive.art().join(path).is_file() && !held(&self.given_up).contains(path);
        let jobs = fetch::jobs(games.iter().map(|g| (&g.key, g.title.as_str(), self.art_of(&g.key))), lacking);
        let fetching = Fetching {
            drive: &self.drive,
            site: &self.site,
            pictures: &self.pictures,
            cancel,
            reserved: &self.reserved,
            give_up: &|path| {
                held(&self.given_up).insert(path.to_path_buf());
            },
            // Pictures show up in `look` once the library has seen them.
            game_done: &|| {
                if let Err(problem) = self.look(&mut |_| {}) {
                    log::warn!("after a download: {problem}");
                }
            },
        };
        let mut report = fetching.run(jobs, login, step);
        // If the SD card is gone, what was there last is still worth showing.
        if self.look(&mut |_| {}).is_err() {
            let _turn = held(&self.looking);
            self.refresh();
        }
        report.wanted = self.wanted();
        report
    }
}

impl Card {
    #[cfg(test)]
    pub(crate) fn reserve(&self, bytes: u64) {
        self.reserved.store(bytes, Ordering::Relaxed);
    }

    fn wanted(&self) -> ArtWanted {
        held(&self.shelf).wanted
    }
}

/// A panic elsewhere cannot leave any of these half changed: each is replaced whole.
fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
