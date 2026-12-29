//! Downloads the art that is lacking. Pictures come before videos, the most visible first, and what is finished stays.

use crate::{
    ArtFile, ArtProblem, ArtReport, ArtStep, Cancel, CardProblem, Login, LoginProblem, Stopped,
    drive::{Drive, PIECE},
    screenscraper::{self, Refusal, ScreenScraper, Session, picture},
    still,
    web::agent,
};
use booty_library::{Art, ArtFrom, GameKey};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use ureq::Agent;

/// Where pictures are that need no login.
#[derive(Debug, Clone)]
pub(crate) struct Pictures {
    pub igdb: String,
    /// Booty's own.
    pub booty: String,
}

impl Default for Pictures {
    fn default() -> Self {
        Self {
            igdb: "https://images.igdb.com/igdb/image/upload/".into(),
            booty: "https://crgklr.github.io/booty-media/art/".into(),
        }
    }
}

const IGDB_AT_ONCE: usize = 4;
/// Whatever ScreenScraper allows, more than this only makes the SD card slower.
const MOST_AT_ONCE: u32 = 6;
const TRIES: u32 = 3;
/// A picture that still does not come is asked for again after these many seconds, while the others go on.
const LATER: [u64; 3] = [5, 20, 60];
/// So many files of one site in a row without an answer, and the connection is gone.
const SILENT: usize = 3;
/// A file the catalog does not know may be larger than it says, but not without end.
const LARGEST_PICTURE: u64 = 40_000_000;
const LARGEST_VIDEO: u64 = 400_000_000;
const TICK: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub(crate) struct Job {
    art: Art,
    /// The games that show it.
    games: Vec<GameKey>,
    title: String,
    /// The video is there, and only its still is not.
    only_still: bool,
}

pub(crate) struct Fetching<'a> {
    pub drive: &'a Drive,
    pub site: &'a ScreenScraper,
    pub pictures: &'a Pictures,
    pub cancel: &'a Cancel,
    /// Room on the SD card that is spoken for.
    pub reserved: &'a AtomicU64,
    pub give_up: &'a dyn Fn(&Path),
    pub game_done: &'a dyn Fn(),
}

/// The files one piece of art becomes: path, bytes to download, and whether they come from ScreenScraper.
pub(crate) fn files(art: &Art) -> impl Iterator<Item = (&Path, u64, bool)> {
    let still = art.clip.iter().filter_map(|clip| clip.poster.as_deref());
    let from_screenscraper = matches!(art.from, ArtFrom::ScreenScraper { .. });
    std::iter::once((art.path.as_path(), art.bytes, from_screenscraper)).chain(still.map(|path| (path, 0, false)))
}

/// Each lacking file once, in the order to get them.
pub(crate) fn jobs<'a>(
    games: impl Iterator<Item = (&'a GameKey, &'a str, &'a [Art])>,
    lacking: impl Fn(&Path) -> bool,
) -> Vec<Job> {
    let mut jobs: Vec<(bool, usize, Job)> = Vec::new();
    let mut known: HashMap<&Path, usize> = HashMap::new();
    for (key, title, art) in games {
        for (rank, art) in art.iter().enumerate() {
            if let Some(&n) = known.get(art.path.as_path()) {
                jobs[n].2.games.push(key.clone());
                continue;
            }
            let (itself, any) = (lacking(&art.path), files(art).any(|(path, ..)| lacking(path)));
            if any {
                known.insert(&art.path, jobs.len());
                let job = Job { art: art.clone(), games: vec![key.clone()], title: title.into(), only_still: !itself };
                jobs.push((art.clip.is_some(), rank, job));
            }
        }
    }
    jobs.sort_by_key(|(video, rank, _)| (*video, *rank));
    jobs.into_iter().map(|(.., job)| job).collect()
}

enum Event {
    Bytes {
        title: String,
        more: u64,
    },
    /// Bytes of a try that failed.
    Lost(u64),
    Waiting(u64),
    Got {
        job: Job,
        still: bool,
    },
    Without {
        job: Job,
        why: ArtProblem,
    },
    Stopped(Stopped),
}

/// The files to get from one site.
struct Line {
    turns: Mutex<VecDeque<Turn>>,
    /// How many files in a row got no answer, and how many of them mean that nobody is there.
    silent: AtomicUsize,
    enough: usize,
    /// Any file has come, so the site can be reached.
    came: AtomicBool,
    /// How many more downloads may begin. There are more workers than that: what has come is looked through while the
    /// next file is on its way.
    free: Mutex<usize>,
    freed: Condvar,
}

/// The right to have one download open. No request to a site is made without it.
struct Seat<'a> {
    line: &'a Line,
    halt: &'a Cancel,
    taken: bool,
}

impl Seat<'_> {
    /// Waits for a free one, or until everything ends.
    fn take(&mut self) {
        let mut free = self.line.free.lock().unwrap_or_else(PoisonError::into_inner);
        while !self.taken && !self.halt.is_cancelled() {
            if *free > 0 {
                *free -= 1;
                self.taken = true;
            } else {
                free = self.line.freed.wait_timeout(free, TICK).unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }

    fn leave(&mut self) {
        if std::mem::take(&mut self.taken) {
            *self.line.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            self.line.freed.notify_one();
        }
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        self.leave();
    }
}

struct Turn {
    job: Job,
    /// How often it was put off.
    round: usize,
    ready: Instant,
}

enum Next {
    Turn(Box<Turn>),
    /// There are more, but not yet.
    Wait,
    End,
}

impl Line {
    fn new(jobs: VecDeque<Job>, seats: usize) -> Self {
        let (enough, ready) = (jobs.len().clamp(2, SILENT), Instant::now());
        let turns = jobs.into_iter().map(|job| Turn { job, round: 0, ready }).collect();
        Self {
            turns: Mutex::new(turns),
            silent: AtomicUsize::new(0),
            enough,
            came: AtomicBool::new(false),
            free: Mutex::new(seats),
            freed: Condvar::new(),
        }
    }

    fn held(&self) -> MutexGuard<'_, VecDeque<Turn>> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> Next {
        let mut turns = self.held();
        let now = Instant::now();
        match turns.iter().position(|turn| turn.ready <= now).and_then(|n| turns.remove(n)) {
            Some(turn) => Next::Turn(Box::new(turn)),
            None if turns.is_empty() => Next::End,
            None => Next::Wait,
        }
    }

    /// Takes note of how one turn ended. `true`: it was not this file's fault, there is no connection.
    fn hear(&self, turn: &Turn, end: &Result<bool, Trouble>) -> bool {
        match end {
            Err(Trouble::Without(ArtProblem::NoAnswer)) => {
                let first = turn.round == 0;
                let silent = self.silent.fetch_add(usize::from(first), Ordering::Relaxed) + usize::from(first);
                let last = turn.round == LATER.len() && !self.came.load(Ordering::Relaxed);
                first && silent >= self.enough || last
            }
            _ => {
                self.silent.store(0, Ordering::Relaxed);
                self.came.fetch_or(end.is_ok(), Ordering::Relaxed);
                false
            }
        }
    }

    /// Whether it is worth asking for this one again later. If so, it gets another turn.
    fn put_off(&self, turn: &Turn, why: ArtProblem) -> bool {
        let rounds = match (&turn.job.art.from, why) {
            (_, ArtProblem::Changed) => 0,
            // Their servers are caches in many places, and one of them can be wrong for a moment.
            (ArtFrom::Igdb { .. } | ArtFrom::Booty { .. }, _) => LATER.len(),
            (ArtFrom::ScreenScraper { .. }, ArtProblem::NoAnswer) => LATER.len(),
            // Each request is one of the person's day, and a miss counts more.
            (ArtFrom::ScreenScraper { .. }, ArtProblem::Damaged) => 1,
            (ArtFrom::ScreenScraper { .. }, ArtProblem::Gone) => 0,
        };
        let name = turn.job.art.path.display();
        let Some(&seconds) = LATER[..rounds].get(turn.round) else {
            log::warn!("{name} did not come: {why}");
            return false;
        };
        log::info!("{name} did not come: {why} Again in {seconds} seconds.");
        let ready = Instant::now() + Duration::from_secs(seconds) / SPEED;
        self.held().push_back(Turn { job: turn.job.clone(), round: turn.round + 1, ready });
        true
    }
}

/// Why one file did not come.
enum Trouble {
    Without(ArtProblem),
    Stop(Stopped),
}

impl From<CardProblem> for Trouble {
    fn from(problem: CardProblem) -> Self {
        Self::Stop(problem.into())
    }
}

/// What all workers share.
struct Shared<'a> {
    drive: &'a Drive,
    agent: Agent,
    pictures: &'a Pictures,
    reserved: &'a AtomicU64,
    /// Set when everything has to end: cancelled, or the SD card failed.
    halt: Cancel,
}

impl Shared<'_> {
    fn halted(&self) -> bool {
        self.halt.is_cancelled()
    }

    /// Sleeps, unless everything ends.
    fn pause(&self, time: Duration) {
        let end = Instant::now() + time;
        while !self.halted() && Instant::now() < end {
            thread::sleep(TICK.min(time));
        }
    }
}

impl Fetching<'_> {
    pub fn run(&self, jobs: Vec<Job>, login: Option<&Login>, step: &mut dyn FnMut(ArtStep)) -> ArtReport {
        let mut report = ArtReport::default();
        let halt = Cancel::new();
        let shared =
            Shared { drive: self.drive, agent: agent(&halt), pictures: self.pictures, reserved: self.reserved, halt };
        let (stills, jobs): (Vec<Job>, Vec<Job>) = jobs.into_iter().partition(|job| job.only_still);
        let (site, pictures): (VecDeque<Job>, VecDeque<Job>) =
            jobs.into_iter().partition(|job| matches!(job.art.from, ArtFrom::ScreenScraper { .. }));
        let mut left: HashMap<GameKey, usize> = HashMap::new();
        for key in stills.iter().chain(&site).chain(&pictures).flat_map(|job| &job.games) {
            *left.entry(key.clone()).or_default() += 1;
        }
        let mut tally = Tally {
            of: stills.len() + site.iter().chain(&pictures).map(|job| files(&job.art).count()).sum::<usize>(),
            total: site.iter().chain(&pictures).map(|job| job.art.bytes).sum(),
            left,
            title: String::new(),
            stopping: HashSet::new(),
        };
        let session = if site.is_empty() { None } else { self.sign_in(&shared, login, &mut report) };
        let threads = session.as_ref().map_or(0, |session| session.account().threads.min(MOST_AT_ONCE) as usize);
        // Without a session nobody works on that line.
        let (site_count, picture_count) = ((2 * threads).min(site.len()), IGDB_AT_ONCE.min(pictures.len()));
        let (site, pictures) = (Line::new(site, threads), Line::new(pictures, IGDB_AT_ONCE));
        let (send, events) = mpsc::channel();
        thread::scope(|scope| {
            for _ in 0..site_count {
                let send = send.clone();
                scope.spawn(|| shared.work(&site, session.as_ref(), send));
            }
            for _ in 0..picture_count {
                let send = send.clone();
                scope.spawn(|| shared.work(&pictures, None, send));
            }
            let still_send = send;
            scope.spawn(|| shared.make_stills(stills, still_send));
            loop {
                if self.cancel.is_cancelled() {
                    shared.halt.cancel();
                }
                match events.recv_timeout(TICK) {
                    Ok(event) => self.take(event, &shared, &mut tally, &mut report, step),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        if self.cancel.is_cancelled() {
            report.stopped.insert(0, Stopped::Cancelled);
        }
        if let Some(session) = &session {
            report.account = Some(session.account());
        }
        report
    }

    fn sign_in(&self, shared: &Shared, login: Option<&Login>, report: &mut ArtReport) -> Option<Session> {
        use crate::Site;
        let session = match login {
            None if self.site.can_download() => Err(Stopped::SignIn),
            None => Err(LoginProblem::NotInThisBuild.into()),
            Some(login) => thread::scope(|scope| {
                let asking = scope.spawn(|| self.site.session(&shared.agent, login));
                while !asking.is_finished() {
                    if self.cancel.is_cancelled() {
                        shared.halt.cancel();
                    }
                    thread::sleep(TICK / 5);
                }
                asking.join().unwrap_or(Err(LoginProblem::Strange)).map_err(Stopped::from)
            }),
        };
        match session {
            Ok(session) => {
                report.account = Some(session.account());
                if session.account().left() > 0 {
                    return Some(session);
                }
                report.stopped.push(Stopped::DayUsedUp(crate::Limit::Requests));
            }
            // `run` says that it was cancelled.
            Err(_) if self.cancel.is_cancelled() => {}
            Err(why) => report.stopped.push(why),
        }
        None
    }

    fn take(
        &self,
        event: Event,
        shared: &Shared,
        tally: &mut Tally,
        report: &mut ArtReport,
        step: &mut dyn FnMut(ArtStep),
    ) {
        match event {
            Event::Bytes { title, more } => {
                report.bytes += more;
                tally.title = title;
                step(tally.coming(report));
            }
            Event::Lost(bytes) => report.bytes -= bytes,
            Event::Waiting(seconds) => step(ArtStep::Waiting { seconds }),
            Event::Got { job, still } => {
                let place = |path: &Path| self.drive.art().join(path);
                let kind = if job.art.clip.is_some() { ArtFile::Video } else { ArtFile::Picture };
                let poster = job.art.clip.as_ref().and_then(|clip| clip.poster.as_ref());
                let mut got: Vec<(ArtFile, PathBuf)> = Vec::new();
                if !job.only_still {
                    got.push((kind, place(&job.art.path)));
                }
                match poster {
                    Some(poster) if still => got.push((ArtFile::Still, place(poster))),
                    Some(poster) => (self.give_up)(poster),
                    None => {}
                }
                for (file, path) in got {
                    report.got += 1;
                    if let Some(key) = job.games.first() {
                        step(ArtStep::Got { key: key.clone(), file, path });
                    }
                }
                tally.title.clone_from(&job.title);
                step(tally.coming(report));
                self.settle(&job, tally, step);
            }
            Event::Without { job, why } => {
                if why != ArtProblem::NoAnswer {
                    files(&job.art).for_each(|(path, ..)| (self.give_up)(path));
                }
                report.without.push((job.title.clone(), why));
                self.settle(&job, tally, step);
            }
            Event::Stopped(why) => {
                if matches!(why, Stopped::Card(_)) {
                    shared.halt.cancel();
                }
                // Several workers run into the same thing.
                if tally.stopping.insert(why.to_string()) {
                    report.stopped.push(why);
                }
            }
        }
    }

    fn settle(&self, job: &Job, tally: &mut Tally, step: &mut dyn FnMut(ArtStep)) {
        let mut done = Vec::new();
        for key in &job.games {
            if let Some(left) = tally.left.get_mut(key) {
                *left -= 1;
                if *left == 0 {
                    done.push(key.clone());
                }
            }
        }
        if !done.is_empty() {
            (self.game_done)();
        }
        done.into_iter().for_each(|key| step(ArtStep::GameDone { key }));
    }
}

/// How far everything has come.
struct Tally {
    of: usize,
    total: u64,
    /// Files each game still waits for.
    left: HashMap<GameKey, usize>,
    title: String,
    stopping: HashSet<String>,
}

impl Tally {
    fn coming(&self, report: &ArtReport) -> ArtStep {
        let (title, bytes) = (self.title.clone(), report.bytes);
        ArtStep::Coming { title, done: report.got, of: self.of, bytes, total: self.total.max(bytes) }
    }
}

impl Shared<'_> {
    /// One worker: takes files from the line until it is empty or something ends it.
    fn work(&self, line: &Line, session: Option<&Session>, send: Sender<Event>) {
        while !self.halted() {
            // Before the turn, so that nothing is asked for after another worker has heard that it must stop.
            let mut seat = Seat { line, halt: &self.halt, taken: false };
            seat.take();
            let turn = match line.next() {
                Next::Turn(turn) => turn,
                Next::Wait => {
                    seat.leave();
                    self.pause(TICK);
                    continue;
                }
                Next::End => return,
            };
            let end = self.get(&turn.job, session, &mut seat, &send);
            // Everything ends already, and a failure is only the echo of it.
            if end.is_err() && self.halted() {
                return;
            }
            let nobody_there = line.hear(&turn, &end);
            let end = match end {
                Err(Trouble::Without(_)) if nobody_there => Err(Trouble::Stop(LoginProblem::NoConnection.into())),
                Err(Trouble::Without(why)) if line.put_off(&turn, why) => continue,
                end => end,
            };
            let event = match end {
                Ok(still) => Event::Got { job: turn.job, still },
                Err(Trouble::Without(why)) => Event::Without { job: turn.job, why },
                Err(Trouble::Stop(why)) => {
                    // The other workers of this site would only hear the same.
                    let left = std::mem::take(&mut *line.held()).len() + 1;
                    log::warn!("{left} files did not come: {why}");
                    Event::Stopped(why)
                }
            };
            let _ = send.send(event); // the receiver outlives every worker
        }
    }

    /// Tries a few times. The answer says whether a clip got its still.
    fn get(
        &self,
        job: &Job,
        session: Option<&Session>,
        seat: &mut Seat,
        send: &Sender<Event>,
    ) -> Result<bool, Trouble> {
        let mut damaged = false;
        for n in 1..=TRIES {
            seat.take();
            if self.halted() {
                break;
            }
            let mut counted = 0;
            match self.try_once(job, session, seat, send, &mut counted) {
                Ok(Some(still)) => return Ok(still),
                Ok(None) => damaged = true,
                Err(Failure::Trouble(trouble)) => {
                    let _ = send.send(Event::Lost(counted));
                    return Err(trouble);
                }
                Err(Failure::Refused(Refusal::Gone)) => return Err(Trouble::Without(ArtProblem::Gone)),
                Err(Failure::Refused(Refusal::Stop(why))) => return Err(Trouble::Stop(why)),
                Err(Failure::Refused(Refusal::NoAnswer)) => damaged = false,
                Err(Failure::Refused(Refusal::Busy)) => {
                    damaged = false;
                    let seconds = u64::from(10 * n);
                    let _ = send.send(Event::Waiting(seconds));
                    self.pause(Duration::from_secs(seconds) / SPEED);
                }
            }
            let _ = send.send(Event::Lost(counted));
            self.pause(Duration::from_secs(u64::from(n)) / SPEED);
        }
        Err(Trouble::Without(if damaged { ArtProblem::Damaged } else { ArtProblem::NoAnswer }))
    }

    /// `None` when what came is not a whole file.
    fn try_once(
        &self,
        job: &Job,
        session: Option<&Session>,
        seat: &mut Seat,
        send: &Sender<Event>,
        counted: &mut u64,
    ) -> Result<Option<bool>, Failure> {
        let art = &job.art;
        let free = self.drive.space()?.free;
        if free < art.bytes {
            return Err(CardProblem::Full.into());
        }
        // The games come first. When they are there, whoever asked can ask again.
        if free - art.bytes < self.reserved.load(Ordering::Relaxed) {
            return Err(Refusal::Stop(Stopped::Cancelled).into());
        }
        let mut from: Box<dyn Read> = match (&art.from, session) {
            (ArtFrom::Igdb { image, cover }, _) => {
                let size = if *cover { "t_cover_big_2x" } else { "t_1080p" };
                Box::new(picture(&self.agent, &format!("{}{size}/{image}.jpg", self.pictures.igdb))?)
            }
            (ArtFrom::Booty { file }, _) => Box::new(picture(&self.agent, &format!("{}{file}", self.pictures.booty))?),
            (ArtFrom::ScreenScraper { platform, game, media }, Some(session)) => {
                Box::new(session.media(platform, game, media, art.clip.is_some())?)
            }
            (ArtFrom::ScreenScraper { .. }, None) => return Err(Refusal::Stop(Stopped::SignIn).into()),
        };
        let place = self.drive.art().join(&art.path);
        let mut partial = self.drive.begin(place.parent().unwrap_or(&place))?;
        let most = if art.clip.is_some() { LARGEST_VIDEO } else { LARGEST_PICTURE }.max(art.bytes);
        let (mut piece, mut start, mut told, mut untold) = (vec![0; PIECE], Vec::new(), Instant::now(), 0);
        loop {
            let count = match from.read(&mut piece) {
                _ if self.halted() => return Err(Refusal::NoAnswer.into()),
                Ok(count) => count,
                Err(_) if partial.written() > 0 => return Ok(None),
                Err(_) => return Err(Refusal::NoAnswer.into()),
            };
            if count > 0 && start.len() < 16 {
                start.extend(&piece[..count.min(16)]);
            }
            partial.write(&piece[..count])?;
            untold += count as u64;
            if count == 0 || told.elapsed() >= TICK {
                let _ = send.send(Event::Bytes { title: job.title.clone(), more: untold });
                *counted += untold;
                (told, untold) = (Instant::now(), 0);
            }
            if count == 0 {
                break;
            }
            if partial.written() > most {
                return Ok(None);
            }
        }
        if screenscraper::is_no_file(&start) {
            return Err(Refusal::Gone.into());
        }
        // All of it is here. Another file can come while this one is looked through.
        drop(from);
        seat.leave();
        let sum: String = partial.settle()?.iter().map(|byte| format!("{byte:02x}")).collect();
        let open = || File::open(partial.path()).map_err(|error| self.drive.problem(&error));
        if sum != art.sha1 {
            match &art.from {
                // IGDB makes its files anew now and then. The number names one picture for good.
                ArtFrom::Igdb { .. } => {
                    if shape(&mut open()?) != Some((art.width, art.height)) {
                        return Ok(None);
                    }
                }
                ArtFrom::Booty { .. } => return Ok(None),
                ArtFrom::ScreenScraper { game, media, .. } => {
                    let Some(session) = session else { return Ok(None) };
                    seat.take();
                    let known = session.checksums(game, media);
                    if !known?.contains(&sum) {
                        return Ok(None);
                    }
                    seat.leave();
                    let fits = match &art.clip {
                        Some(clip) => still::fits(&mut open()?, (art.width, art.height), clip.start, clip.end),
                        None => shape(&mut open()?).is_some_and(|shape| alike(shape, (art.width, art.height))),
                    };
                    if !fits {
                        return Err(Failure::Trouble(Trouble::Without(ArtProblem::Changed)));
                    }
                }
            }
            log::info!("{} is not the edition the catalog knows, but fits", art.path.display());
        }
        let still = self.still(art, partial.path())?;
        partial.name(&place)?;
        Ok(Some(still))
    }

    fn make_stills(&self, jobs: Vec<Job>, send: Sender<Event>) {
        for job in jobs {
            if self.halted() {
                return;
            }
            let event = match self.still(&job.art, &self.drive.art().join(&job.art.path)) {
                Ok(still) => Event::Got { job, still },
                Err(problem) => Event::Stopped(problem.into()),
            };
            let _ = send.send(event);
        }
    }

    /// Makes the still of a clip. `false`: the clip has none, or none can be made. The door does without it.
    fn still(&self, art: &Art, clip: &Path) -> Result<bool, CardProblem> {
        let Some((start, poster)) = art.clip.as_ref().and_then(|c| Some((c.start, c.poster.as_ref()?))) else {
            return Ok(false);
        };
        let mut file = File::open(clip).map_err(|error| self.drive.problem(&error))?;
        let jpeg = match still::make(&mut std::io::BufReader::new(&mut file), start) {
            Ok(jpeg) => jpeg,
            Err(error) => {
                log::warn!("no still for {}: {error}", art.path.display());
                return Ok(false);
            }
        };
        let place = self.drive.art().join(poster);
        let mut partial = self.drive.begin(place.parent().unwrap_or(&place))?;
        partial.write(&jpeg)?;
        partial.settle()?;
        partial.name(&place)?;
        Ok(true)
    }
}

/// Tests do not wait as long as people do.
const SPEED: u32 = if cfg!(test) { 100 } else { 1 };

enum Failure {
    Refused(Refusal),
    Trouble(Trouble),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<CardProblem> for Failure {
    fn from(problem: CardProblem) -> Self {
        Self::Trouble(problem.into())
    }
}

/// The same picture in another size still fits the crops, which are fractions of it.
fn alike(one: (u32, u32), other: (u32, u32)) -> bool {
    let ratio = |(width, height): (u32, u32)| f64::from(width) / f64::from(height.max(1));
    (ratio(one) / ratio(other) - 1.0).abs() < 0.02
}

/// Width and height of a PNG or JPEG file.
fn shape(file: &mut impl Read) -> Option<(u32, u32)> {
    let mut start = [0; 24];
    file.read_exact(&mut start).ok()?;
    let number = |bytes: &[u8]| bytes.iter().fold(0, |n, &b| n << 8 | u32::from(b));
    if start.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((number(&start[16..20]), number(&start[20..24])));
    }
    if !start.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut rest = std::io::BufReader::new(start[2..].chain(file));
    loop {
        let mut head = [0; 4];
        rest.read_exact(&mut head).ok()?;
        let length = u64::from(number(&head[2..])).checked_sub(2)?;
        match head[..2] {
            [0xFF, 0xC4 | 0xC8 | 0xCC] => {}
            [0xFF, 0xC0..=0xCF] => {
                let mut frame = [0; 5];
                rest.read_exact(&mut frame).ok()?;
                return Some((number(&frame[3..5]), number(&frame[1..3])));
            }
            [0xFF, _] => {}
            _ => return None,
        }
        std::io::copy(&mut rest.by_ref().take(length), &mut std::io::sink()).ok()?;
    }
}
