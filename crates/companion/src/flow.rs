//! What the app is doing, and what comes next. No screens, no threads, no clock: news goes in, orders come out.

use crate::{
    pace::Pace,
    release::{Release, newer},
};
use booty_cardmaker::{Download, Drive, DriveId, GAMES_VOLUME, Problem, Progress, Stage};
use booty_outfit::{
    AddReport, AddStep, ArtReport, ArtStep, CardProblem, Dropped, GameKey, LoginProblem, OpenProblem, Refused,
    RemoveReport, Removing, ScanStep, Shelf, Space, Stopped,
};
use std::{path::PathBuf, time::Duration};

/// What has happened elsewhere.
#[derive(Debug)]
pub enum News {
    Drives(Vec<Drive>),
    /// The login kept from last time, once the keychain has answered.
    Known(Option<String>),
    /// What there is to put on SD cards.
    Newest(Result<Release, Problem>),
    /// How much of the new version of this app is here, 0 to 1.
    FetchingApp(f32),
    AppFetched(Result<PathBuf, String>),
    AppReplaced(Result<(), String>),
    /// What there is to send is in a file, and it is shown.
    Reported(Result<(), String>),
    Making(Progress),
    /// The SD card is made, and this is what the computer calls it now.
    Made(Result<DriveId, Problem>),
    Updated(Result<(), Problem>),
    Opened(Result<Opened, CannotOpen>),
    Scanning(ScanStep, Shelf),
    Scanned(Result<Shelf, Stopped>),
    Adding(AddStep, Option<Shelf>),
    Added(AddReport, Shelf, Option<Space>),
    Removing(Removing),
    Removed(RemoveReport, Shelf, Option<Space>),
    Art(ArtStep, Option<Shelf>),
    ArtDone(ArtReport, Shelf, Option<Space>),
    /// The name that signed in.
    SignedIn(Result<String, LoginProblem>),
    Ejected(Result<(), Problem>),
}

#[derive(Debug, Clone)]
pub struct Opened {
    pub space: Option<Space>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum CannotOpen {
    #[error(transparent)]
    Maker(Problem),
    #[error(transparent)]
    Outfit(OpenProblem),
}

/// What to have done. Each long one ends with its own news.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// Asks again what the newest Booty is.
    Look,
    FetchApp(Download),
    ReplaceApp(PathBuf),
    /// Opens the new version. `Quit` comes next.
    Reopen,
    Make(Drive, Download),
    Update(Download),
    Open(Drive),
    Add(Vec<PathBuf>),
    Art,
    /// Deletes these games. The person has said yes.
    Remove(Vec<GameKey>),
    /// Ends the copying. Art goes on.
    StopAdding,
    /// Whatever is going on. Its news still comes.
    Stop,
    Eject(DriveId),
    SignOut,
    /// Puts what there is to send in a file. With the drives that may have the Pi's log.
    Report(Option<PathBuf>),
    /// Everything has ended, so the window can close.
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Scene {
    PutIn,
    /// A Booty SD card is being opened. It may have been made just now.
    Opening {
        drive: Drive,
        made: bool,
    },
    Pick,
    Erase(Drive),
    Making {
        drive: Drive,
        update: bool,
        progress: Option<Progress>,
        left: Option<Duration>,
        stopping: bool,
    },
    Failed {
        drive: Drive,
        failure: Failure,
        why: String,
        again: Again,
    },
    /// The open SD card and its games.
    Shelf,
    /// It came out while it was in use.
    Pulled,
    Ejecting,
    SendOff {
        games: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    BadCard,
    /// Writing began and did not end: there is nothing on the SD card now.
    Unfinished,
    Offline,
    Permission,
    NoImage,
    /// There is a newer Booty, and it needs a newer app.
    OldApp,
    NotBooty,
    Other,
}

/// What trying again means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    Make,
    Open,
    Update,
    Eject,
}

/// Replacing this app with a newer one. It never closes in the middle of work.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Renewal {
    #[default]
    Resting,
    Fetching(f32),
    Fetched(PathBuf),
    Replacing,
    Replaced,
    Failed(String),
}

/// The file someone sends when something went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Report {
    #[default]
    Resting,
    Saving,
    Saved,
    Failed,
}

/// On top of the scene, which goes on underneath.
#[derive(Debug, Clone, PartialEq)]
pub enum Over {
    LeftOut,
    SignIn { trouble: String, asking: bool },
    Settings,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    Resting,
    Looking { done: usize, of: usize },
    Copying { title: String, done: usize, of: usize, written: u64, total: u64, left: Option<Duration> },
    Art { title: String, bytes: u64, total: u64, left: Option<Duration> },
    Removing { title: String, done: usize, of: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    SignIn,
    Tomorrow { games: usize },
    Offline,
    Full { games: usize },
    NoArt,
    Other(String),
}

#[derive(Debug)]
pub struct Card {
    pub drive: Drive,
    pub shelf: Shelf,
    pub space: Option<Space>,
    pub version: Option<String>,
    pub work: Work,
    pub stopping: bool,
    pub refused: Vec<Dropped>,
    pub notice: Option<Notice>,
    /// The games the shelf asks about: whether to remove them.
    pub picked: Vec<GameKey>,
    /// These are being removed, or will be when the art has stopped.
    pub going: Vec<GameKey>,
    /// Being copied now, and dropped since.
    batch: Vec<PathBuf>,
    queue: Vec<PathBuf>,
    /// What the files of the batch are called until each has been read.
    names: Vec<String>,
    /// Of the batch, not on the SD card yet.
    waiting: usize,
    /// These files were on their way when the SD card came out, so some of them can be there already.
    resumed: bool,
    /// The art was asked for since the last new game. What did not come will not come now.
    asked_for_art: bool,
    /// How far the art is that comes while games are copied. `work` is the copying then.
    behind: Option<Work>,
    /// The art ended early, and it is no use to ask again before the copying has ended.
    art_waits: bool,
    /// Copied, and their art is still coming, in the order they were copied. They go to their places when it is there.
    pub without_art: Vec<GameKey>,
    /// Added since that was last said. It is said when nothing is left to do for them.
    added: Vec<GameKey>,
    then: Then,
}

/// What waits for the work to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    CarryOn,
    Update,
    Eject,
    Erase,
    Remove,
}

pub struct Flow {
    pub scene: Scene,
    pub over: Option<Over>,
    pub drives: Vec<Drive>,
    pub card: Option<Card>,
    /// Who is signed in to ScreenScraper. The outer `None`: the keychain has not answered yet.
    pub login: Option<Option<String>>,
    release: Release,
    pub renewal: Renewal,
    pub report: Report,
    /// This app can ask what the newest Booty is.
    can_look: bool,
    /// An SD card is to be made as soon as that is known.
    awaited: bool,
    can_download: bool,
    /// Left alone until it is taken out: it was ejected, or the person wants another.
    passed: Option<DriveId>,
    /// Dropped while no SD card was open for them. The next one that is gets them.
    held: Vec<PathBuf>,
    /// Notices that were answered with OK, or Not now, are not shown again.
    seen_sign_in: bool,
    seen_no_art: bool,
    closing: bool,
    pace: Pace,
    art_pace: Pace,
}

type Orders = Vec<Order>;

impl Flow {
    pub fn new(can_look: bool, can_download: bool) -> Self {
        Self {
            scene: Scene::PutIn,
            over: None,
            drives: Vec::new(),
            card: None,
            login: None,
            release: Release::default(),
            renewal: Renewal::Resting,
            report: Report::Resting,
            can_look,
            awaited: false,
            can_download,
            passed: None,
            held: Vec::new(),
            seen_sign_in: false,
            seen_no_art: false,
            closing: false,
            pace: Pace::default(),
            art_pace: Pace::default(),
        }
    }

    /// The SD cards to pick from.
    pub fn choices(&self) -> Vec<&Drive> {
        self.drives.iter().filter(|d| self.passed.as_ref() != Some(&d.id)).collect()
    }

    pub fn can_update(&self) -> bool {
        let there = self.card.as_ref().and_then(|c| c.version.as_deref());
        self.release.update.as_ref().is_some_and(|(_, version)| newer(version, there))
    }

    /// The open SD card could have a newer Booty, but not from this app.
    pub fn needs_new_app(&self) -> bool {
        let there = self.card.as_ref().map(|c| c.version.as_deref());
        there.zip(self.release.beyond.as_deref()).is_some_and(|(there, version)| newer(version, there))
    }

    /// The newer version of this app, if there is one.
    pub fn new_app(&self) -> Option<&str> {
        self.release.app.as_ref().map(|(version, _)| version.as_str())
    }

    /// There is a file of it for this kind of computer.
    pub fn can_fetch_app(&self) -> bool {
        self.release.app.as_ref().is_some_and(|(_, file)| file.is_some())
    }

    /// The newer Booty for SD cards.
    pub fn new_booty(&self) -> Option<&str> {
        self.release.update.as_ref().map(|(_, version)| version.as_str())
    }

    pub fn update_app(&mut self) -> Orders {
        let Some((_, Some(file))) = &self.release.app else { return Vec::new() };
        if !matches!(self.renewal, Renewal::Resting | Renewal::Failed(_)) {
            return Vec::new();
        }
        self.renewal = Renewal::Fetching(0.0);
        vec![Order::FetchApp(file.clone())]
    }

    /// Goes on with it when nothing else is going on.
    fn renew(&mut self) -> Orders {
        if self.closing || !self.at_rest() {
            return Vec::new();
        }
        match std::mem::take(&mut self.renewal) {
            Renewal::Fetched(file) => {
                self.renewal = Renewal::Replacing;
                vec![Order::ReplaceApp(file)]
            }
            Renewal::Replaced => {
                self.closing = true;
                vec![Order::Reopen, Order::Quit]
            }
            other => {
                self.renewal = other;
                Vec::new()
            }
        }
    }

    /// How many games went no further when the SD card came out.
    pub fn waiting(&self) -> usize {
        self.card.as_ref().map_or(0, |c| c.waiting + c.queue.len())
    }

    /// What the games on their way to the SD card are called, the one being copied first.
    pub fn coming(&self) -> Vec<&str> {
        let Some(card) = &self.card else { return Vec::new() };
        let Work::Copying { title, done, .. } = &card.work else { return Vec::new() };
        let rest = card.names.iter().skip(done + 1).map(String::as_str);
        Some(title.as_str()).filter(|title| !title.is_empty()).into_iter().chain(rest).collect()
    }

    pub fn news(&mut self, news: News, now: Duration) -> Orders {
        let mut orders = self.take_in(news, now);
        if let Some(card) = &mut self.card {
            let lacks = |key: &GameKey| card.shelf.games.iter().any(|g| g.key == *key && g.art.have < g.art.of);
            let over = card.work == Work::Resting;
            card.without_art.retain(|key| !over && lacks(key));
            card.picked.retain(|key| card.shelf.games.iter().any(|g| g.key == *key));
        }
        if self.closing && self.at_rest() {
            orders = vec![Order::Quit];
        }
        orders.extend(self.renew());
        orders
    }

    fn take_in(&mut self, news: News, now: Duration) -> Orders {
        match news {
            News::Drives(drives) => return self.drives(drives),
            News::Known(name) => {
                self.login = Some(name);
                return self.carry_on();
            }
            News::Newest(end) => return self.newest(end),
            News::FetchingApp(share) => self.renewal = Renewal::Fetching(share),
            News::AppFetched(end) => self.renewal = end.map_or_else(Renewal::Failed, Renewal::Fetched),
            News::AppReplaced(end) => self.renewal = end.map_or_else(Renewal::Failed, |()| Renewal::Replaced),
            News::Reported(end) => self.report = if end.is_ok() { Report::Saved } else { Report::Failed },
            News::Making(at) => {
                let time = self.pace.left(now, at.done, at.total);
                if let Scene::Making { progress, left, .. } = &mut self.scene {
                    if progress.is_none_or(|p| p.stage != at.stage) {
                        self.pace = Pace::default();
                    }
                    (*progress, *left) = (Some(at), time);
                }
            }
            News::Made(end) => return self.made(end),
            News::Updated(end) => return self.updated(end),
            News::Opened(end) => return self.opened(end),
            News::Scanning(step, shelf) => {
                if let Some(card) = self.card.as_mut().filter(|c| matches!(c.work, Work::Looking { .. })) {
                    card.shelf = shelf;
                    if let (ScanStep::Reading { done, of } | ScanStep::Fingerprints { done, of }, false) =
                        (step, card.stopping)
                    {
                        card.work = Work::Looking { done, of };
                    }
                }
            }
            News::Scanned(end) => {
                let Some(card) = working(&mut self.card) else { return Vec::new() };
                match end {
                    Ok(shelf) => card.shelf = shelf,
                    Err(why) => return self.interrupted(why),
                }
                return self.work_ended();
            }
            News::Adding(step, shelf) => return self.adding(step, shelf, now),
            News::Added(report, shelf, space) => return self.added(report, shelf, space),
            News::Removing(Removing { title, done, of }) => {
                if let Some(card) = self.card.as_mut().filter(|c| matches!(c.work, Work::Removing { .. })) {
                    card.work = Work::Removing { title, done, of };
                }
            }
            News::Removed(report, shelf, space) => return self.removed(report, shelf, space),
            News::Art(step, shelf) => {
                let Some(card) = self.card.as_mut().filter(|card| card.art_comes()) else { return Vec::new() };
                if let Some(shelf) = shelf {
                    card.shelf = shelf;
                }
                match step {
                    ArtStep::Coming { title, bytes, total, .. } => {
                        let left = self.art_pace.left(now, bytes, total);
                        *card.behind.as_mut().unwrap_or(&mut card.work) = Work::Art { title, bytes, total, left };
                    }
                    // Also when some of it cannot be had.
                    ArtStep::GameDone { key } => card.without_art.retain(|game| *game != key),
                    _ => {}
                }
            }
            News::ArtDone(report, shelf, space) => return self.art_done(report, shelf, space),
            News::SignedIn(end) => return self.signed_in(end),
            News::Ejected(end) => return self.ejected(end),
        }
        Vec::new()
    }

    // ---- SD cards coming and going

    fn drives(&mut self, drives: Vec<Drive>) -> Orders {
        self.drives = drives;
        if self.passed.as_ref().is_some_and(|id| !self.is_in(id)) {
            self.passed = None;
        }
        match &self.scene {
            Scene::PutIn | Scene::Pick => self.choose(),
            Scene::Opening { drive, .. } | Scene::Erase(drive) if !self.is_in(&drive.id) => {
                self.card = None;
                self.choose()
            }
            // An SD card that lost its work is worth a word, also after it is out.
            Scene::Failed { drive, failure, .. } if !self.is_in(&drive.id) => {
                if *failure == Failure::Unfinished && self.choices().is_empty() {
                    return Vec::new();
                }
                self.card = None;
                self.choose()
            }
            Scene::Shelf => {
                let gone = self.card.as_ref().is_some_and(|c| !self.is_in(&c.drive.id));
                if gone { self.pulled() } else { Vec::new() }
            }
            Scene::Pulled => {
                let Some(old) = self.card.as_ref().map(|c| c.drive.id.clone()) else { return self.choose() };
                let same = |id: &DriveId| (&id.model, &id.serial, id.size) == (&old.model, &old.serial, old.size);
                match self.drives.iter().find(|d| d.is_booty() && same(&d.id)).cloned() {
                    Some(drive) => self.open(drive),
                    None => Vec::new(),
                }
            }
            Scene::SendOff { .. } if !self.choices().is_empty() => self.choose(),
            _ => Vec::new(),
        }
    }

    fn is_in(&self, id: &DriveId) -> bool {
        self.drives.iter().any(|d| d.id == *id)
    }

    /// Which screen the SD cards that are in ask for. The only Booty one is opened without a question.
    fn choose(&mut self) -> Orders {
        let choices = self.choices();
        let mut booty = choices.iter().filter(|d| d.is_booty());
        if let (Some(&drive), None) = (booty.next(), booty.next()) {
            let drive = drive.clone();
            return self.open(drive);
        }
        self.scene = if choices.is_empty() { Scene::PutIn } else { Scene::Pick };
        Vec::new()
    }

    fn open(&mut self, drive: Drive) -> Orders {
        self.scene = Scene::Opening { drive: drive.clone(), made: false };
        vec![Order::Open(drive)]
    }

    pub fn pick(&mut self, n: usize) -> Orders {
        let Some(drive) = self.choices().get(n).map(|d| (*d).clone()) else { return Vec::new() };
        if drive.is_booty() {
            return self.open(drive);
        }
        self.erase(drive)
    }

    /// Asks. There is no need to frighten anyone when there is nothing to write.
    fn erase(&mut self, drive: Drive) -> Orders {
        if self.release.beyond.is_some() {
            return self.fail(drive, Failure::OldApp, String::new(), Again::Make);
        }
        // It may not be known yet, or not without internet. That is seen before anything is erased.
        if self.release.image.is_none() && !self.can_look {
            return self.fail(drive, Failure::NoImage, String::new(), Again::Make);
        }
        self.scene = Scene::Erase(drive);
        Vec::new()
    }

    /// Erase it.
    pub fn erase_it(&mut self) -> Orders {
        let Scene::Erase(drive) = &self.scene else { return Vec::new() };
        let drive = drive.clone();
        self.make(drive)
    }

    fn make(&mut self, drive: Drive) -> Orders {
        self.card = None;
        self.start_making(drive.clone(), false);
        self.awaited = self.release.image.is_none();
        vec![self.release.image.clone().map_or(Order::Look, |image| Order::Make(drive, image))]
    }

    fn newest(&mut self, end: Result<Release, Problem>) -> Orders {
        let awaited = std::mem::take(&mut self.awaited);
        let making = match &self.scene {
            Scene::Making { drive, .. } => Some(drive.clone()),
            _ => None,
        };
        match (end, making) {
            // What is being written stays what it is.
            (_, Some(_)) if !awaited => {}
            (Ok(release), None) => self.release = release,
            (Ok(release), Some(drive)) => {
                self.release = release;
                if self.release.image.is_some() {
                    return self.make(drive);
                }
                return self.fail(drive, Failure::OldApp, String::new(), Again::Make);
            }
            (Err(_), None) => {}
            (Err(problem), Some(drive)) => {
                let failure = if problem == Problem::Offline { Failure::Offline } else { Failure::Other };
                return self.fail(drive, failure, problem.to_string(), Again::Make);
            }
        }
        Vec::new()
    }

    fn start_making(&mut self, drive: Drive, update: bool) {
        self.pace = Pace::default();
        self.scene = Scene::Making { drive, update, progress: None, left: None, stopping: false };
    }

    /// The harmless answer to any question.
    pub fn keep(&mut self) -> Orders {
        match self.scene.clone() {
            Scene::Erase(_) if self.card.is_some() => self.back_to_shelf(),
            Scene::Erase(_) => self.choose(),
            Scene::Shelf => {
                self.card.iter_mut().for_each(|c| c.picked.clear());
                Vec::new()
            }
            Scene::Failed { drive, failure: Failure::BadCard, .. } => self.make(drive),
            Scene::Failed { .. } if self.card.is_some() => self.back_to_shelf(),
            Scene::Failed { drive, again, .. } => {
                if again == Again::Open {
                    self.passed = Some(drive.id);
                }
                self.choose()
            }
            _ => Vec::new(),
        }
    }

    /// The other answer.
    pub fn again(&mut self) -> Orders {
        let Scene::Failed { drive, failure, again, .. } = self.scene.clone() else { return self.erase_it() };
        if !self.is_in(&drive.id) {
            self.card = None;
            return self.choose();
        }
        match (failure, again) {
            (Failure::BadCard, _) => {
                self.passed = Some(drive.id);
                self.choose()
            }
            (Failure::NoImage, _) => self.keep(),
            (Failure::OldApp, _) => {
                self.over = Some(Over::Settings);
                self.keep()
            }
            (Failure::NotBooty, _) => self.erase(drive),
            (_, Again::Make) => self.make(drive),
            (_, Again::Open) => self.open(drive),
            (_, Again::Update) => self.update(),
            (_, Again::Eject) => self.eject(),
        }
    }

    fn fail(&mut self, drive: Drive, failure: Failure, why: String, again: Again) -> Orders {
        self.scene = Scene::Failed { drive, failure, why, again };
        Vec::new()
    }

    fn made(&mut self, end: Result<DriveId, Problem>) -> Orders {
        let Scene::Making { drive, progress, .. } = &self.scene else { return Vec::new() };
        let mut drive = drive.clone();
        let written = progress.is_some_and(|p| matches!(p.stage, Stage::Writing | Stage::CheckingCard));
        let problem = match end {
            Ok(id) => {
                drive.becomes_booty(id);
                self.scene = Scene::Opening { drive: drive.clone(), made: true };
                return vec![Order::Open(drive)];
            }
            Err(problem) => problem,
        };
        let failure = match problem {
            Problem::Canceled if !written => {
                return self.choose();
            }
            Problem::BadCard => Failure::BadCard,
            Problem::Canceled | Problem::CardGone if written => Failure::Unfinished,
            Problem::Offline => Failure::Offline,
            Problem::NotAllowed => Failure::Permission,
            _ => Failure::Other,
        };
        self.fail(drive, failure, problem.to_string(), Again::Make)
    }

    pub fn stop_making(&mut self) -> Orders {
        // Nothing has begun.
        if std::mem::take(&mut self.awaited) {
            return self.choose();
        }
        let Scene::Making { stopping, .. } = &mut self.scene else { return Vec::new() };
        *stopping = true;
        vec![Order::Stop]
    }

    fn updated(&mut self, end: Result<(), Problem>) -> Orders {
        let Scene::Making { drive, .. } = &self.scene else { return Vec::new() };
        let drive = drive.clone();
        match end {
            Ok(()) => {
                let version = self.release.update.as_ref().map(|(_, version)| version.clone());
                if let Some(card) = &mut self.card {
                    card.version = version;
                }
                self.back_to_shelf()
            }
            Err(Problem::Canceled) => self.back_to_shelf(),
            Err(Problem::CardGone) => self.pulled(),
            Err(problem) => {
                let failure = if problem == Problem::Offline { Failure::Offline } else { Failure::Other };
                self.fail(drive, failure, problem.to_string(), Again::Update)
            }
        }
    }

    // ---- the open SD card

    fn opened(&mut self, end: Result<Opened, CannotOpen>) -> Orders {
        let Scene::Opening { drive, .. } = &self.scene else { return Vec::new() };
        let drive = drive.clone();
        let opened = match end {
            Ok(opened) => opened,
            Err(why) => {
                self.card = None;
                let failure = match why {
                    CannotOpen::Maker(Problem::NotBooty) | CannotOpen::Outfit(OpenProblem::NotBooty) => {
                        Failure::NotBooty
                    }
                    CannotOpen::Maker(Problem::CardGone) => return self.choose(),
                    _ => Failure::Other,
                };
                return self.fail(drive, failure, why.to_string(), Again::Open);
            }
        };
        // What was on its way when it came out goes first.
        let (mut queue, mut refused) = (Vec::new(), Vec::new());
        if let Some(old) = self.card.take() {
            queue = old.batch;
            queue.extend(old.queue);
            refused = old.refused;
        }
        let resumed = !queue.is_empty();
        queue.append(&mut self.held);
        self.card = Some(Card {
            drive,
            shelf: Shelf::default(),
            space: opened.space,
            version: opened.version,
            work: Work::Looking { done: 0, of: 0 },
            stopping: false,
            refused,
            notice: None,
            picked: Vec::new(),
            going: Vec::new(),
            batch: Vec::new(),
            resumed,
            queue,
            names: Vec::new(),
            waiting: 0,
            asked_for_art: false,
            behind: None,
            art_waits: false,
            without_art: Vec::new(),
            added: Vec::new(),
            then: Then::CarryOn,
        });
        self.scene = Scene::Shelf;
        Vec::new()
    }

    fn back_to_shelf(&mut self) -> Orders {
        self.scene = Scene::Shelf;
        if let Some(card) = &mut self.card {
            card.queue.append(&mut self.held);
        }
        self.carry_on()
    }

    /// How many games were added, once: when they are all there, with the art that can be had.
    pub fn take_added(&mut self) -> Option<usize> {
        let card = self.card.as_mut().filter(|card| self.scene == Scene::Shelf && card.work == Work::Resting)?;
        let added = std::mem::take(&mut card.added).len();
        // Trouble is the news then.
        (added > 0 && !matches!(card.notice, Some(Notice::Full { .. } | Notice::Other(_)))).then_some(added)
    }

    /// The scan or the copying has ended. Art that came meanwhile is what is seen now.
    fn work_ended(&mut self) -> Orders {
        if let Some(card) = &mut self.card {
            card.work = card.behind.take().unwrap_or(Work::Resting);
            card.art_waits = false;
            card.stopping &= card.work != Work::Resting && (card.then != Then::CarryOn || self.closing);
        }
        self.carry_on()
    }

    /// Starts what can be done on the open SD card now. Games and art can come at the same time, all else goes alone.
    fn carry_on(&mut self) -> Orders {
        let Some(card) = &mut self.card else { return Vec::new() };
        let here = matches!(self.scene, Scene::Shelf | Scene::Ejecting);
        if !here || self.closing || (card.then != Then::CarryOn && card.work != Work::Resting) {
            return Vec::new();
        }
        match std::mem::replace(&mut card.then, Then::CarryOn) {
            Then::CarryOn => {}
            Then::Eject => {
                self.scene = Scene::Ejecting;
                return vec![Order::Eject(card.drive.id.clone())];
            }
            Then::Update => {
                let Some((update, _)) = self.release.update.clone() else { return Vec::new() };
                let drive = card.drive.clone();
                self.start_making(drive, true);
                return vec![Order::Update(update)];
            }
            Then::Erase => {
                let drive = card.drive.clone();
                return self.erase(drive);
            }
            Then::Remove => {
                card.work = Work::Removing { title: String::new(), done: 0, of: card.going.len() };
                // With fewer games there is more room, and what went wrong before may go right now.
                if matches!(card.notice, Some(Notice::Full { .. } | Notice::Other(_))) {
                    card.notice = None;
                    card.asked_for_art = false;
                }
                return vec![Order::Remove(card.going.clone())];
            }
        }
        let mut orders = Vec::new();
        if !card.queue.is_empty() && matches!(card.work, Work::Resting | Work::Art { .. }) {
            card.batch = std::mem::take(&mut card.queue);
            card.names.clear();
            card.waiting = card.batch.len();
            card.notice = None;
            let of = card.batch.len();
            let copying = Work::Copying { title: String::new(), done: 0, of, written: 0, total: 0, left: None };
            card.behind = Some(std::mem::replace(&mut card.work, copying)).filter(|work| *work != Work::Resting);
            self.pace = Pace::default();
            orders.push(Order::Add(card.batch.clone()));
        }
        orders.extend(self.start_art());
        orders
    }

    /// Asks for what the games that are there lack, also while others are still being copied.
    fn start_art(&mut self) -> Option<Order> {
        let card = self.card.as_mut()?;
        let done = card.asked_for_art || card.art_waits || card.art_comes() || card.shelf.wanted.files == 0;
        let leaving = card.then != Then::CarryOn || self.closing || self.scene != Scene::Shelf;
        let alone = matches!(card.work, Work::Looking { .. } | Work::Removing { .. });
        if done || leaving || alone || self.login.is_none() {
            return None;
        }
        card.asked_for_art = true;
        card.notice = None;
        let art = Work::Art { title: String::new(), bytes: 0, total: card.shelf.wanted.bytes, left: None };
        if card.work == Work::Resting {
            card.work = art;
        } else {
            card.behind = Some(art);
        }
        self.art_pace = Pace::default();
        Some(Order::Art)
    }

    /// Something else comes first: now if nothing is going on, or as soon as that has ended.
    fn first(&mut self, then: Then) -> Orders {
        let Some(card) = &mut self.card else { return Vec::new() };
        card.then = then;
        card.picked.clear();
        if card.work == Work::Resting {
            return self.carry_on();
        }
        card.stopping = true;
        vec![Order::Stop]
    }

    pub fn drop_files(&mut self, files: Vec<PathBuf>) -> Orders {
        if files.is_empty() {
            return Vec::new();
        }
        self.over = None;
        let Some(card) = self.card.as_mut().filter(|_| matches!(self.scene, Scene::Shelf | Scene::Pulled)) else {
            // Nothing that is dropped is lost: it waits for an SD card.
            self.held.extend(files);
            return Vec::new();
        };
        card.queue.extend(files);
        card.picked.clear();
        self.carry_on()
    }

    fn adding(&mut self, step: AddStep, shelf: Option<Shelf>, now: Duration) -> Orders {
        let Some(card) = working(&mut self.card) else { return Vec::new() };
        if let Some(shelf) = shelf {
            card.shelf = shelf;
        }
        let Work::Copying { title, done, of, written, total, left } = &mut card.work else { return Vec::new() };
        match step {
            AddStep::Copying { title: t, done: d, of: o, written: w, total: all } => {
                *left = self.pace.left(now, w, all);
                (*title, *done, *of, *written, *total) = (t, d, o, w, all);
            }
            AddStep::Found(names) => card.names = names,
            AddStep::Reading { done: d, of: o, .. } => {
                (*title, *done, *of) = (card.names.get(d).cloned().unwrap_or_default(), d, o);
            }
            AddStep::Checking { done: d, of: o, .. } => (*done, *of) = (d, o),
            // Its art need not wait for the others.
            AddStep::Added(added) => {
                card.asked_for_art = false;
                if !added.another_version {
                    card.without_art.push(added.key);
                }
                *done += 1;
                *title = card.names.get(*done).cloned().unwrap_or_default();
            }
            AddStep::Looking { .. } | AddStep::Refused(_) => {}
        }
        card.waiting = of.saturating_sub(*done);
        self.start_art().into_iter().collect()
    }

    fn added(&mut self, report: AddReport, shelf: Shelf, space: Option<Space>) -> Orders {
        let Some(card) = working(&mut self.card) else { return Vec::new() };
        let resumed = std::mem::take(&mut card.resumed);
        card.shelf = shelf;
        card.space = space.or(card.space);
        if !report.added.is_empty() {
            card.added.extend(report.added.iter().map(|added| added.key.clone()));
            // What comes now was asked for when the last one of them was there.
            card.asked_for_art &= card.art_comes();
        }
        let rest = card.waiting;
        let refused: Vec<Dropped> = report
            .refused
            .into_iter()
            .filter(|d| !(resumed && matches!(d.why, Refused::AlreadyThere { .. })))
            .collect();
        let too_big = refused.iter().filter(|d| matches!(d.why, Refused::TooBig { .. })).count();
        // With nothing new to see, what was wrong is the news.
        if report.added.is_empty() && !refused.is_empty() && too_big == 0 && self.over.is_none() {
            self.over = Some(Over::LeftOut);
        }
        card.refused.extend(refused);
        let no_room = match report.stopped {
            Some(Stopped::Card(CardProblem::Full)) => (rest + too_big).max(1),
            Some(Stopped::Cancelled) | None => too_big,
            Some(why) => return self.interrupted(why),
        };
        card.batch.clear();
        card.waiting = 0;
        let orders = self.work_ended();
        // The art can start, but what did not fit is still said.
        if let Some(card) = self.card.as_mut().filter(|_| no_room > 0) {
            card.notice = Some(Notice::Full { games: no_room });
        }
        orders
    }

    /// The SD card itself stopped the work.
    fn interrupted(&mut self, why: Stopped) -> Orders {
        if why == Stopped::Card(CardProblem::Gone) {
            return self.pulled();
        }
        // Before the next files begin, or those would be forgotten.
        if let Some(card) = self.card.as_mut().filter(|_| why != Stopped::Cancelled) {
            card.batch.clear();
            card.waiting = 0;
        }
        let orders = self.work_ended();
        if let Some(card) = self.card.as_mut().filter(|_| why != Stopped::Cancelled) {
            card.notice = Some(Notice::Other(why.to_string()));
        }
        orders
    }

    fn pulled(&mut self) -> Orders {
        let Some(card) = &mut self.card else { return self.choose() };
        self.over = None;
        let busy = card.work != Work::Resting;
        card.work = Work::Resting;
        card.behind = None;
        card.stopping = false;
        card.picked.clear();
        card.going.clear();
        let ejecting = card.then == Then::Eject;
        if ejecting && card.batch.is_empty() {
            self.card = None;
            return self.choose();
        }
        self.scene = Scene::Pulled;
        if busy { vec![Order::Stop] } else { Vec::new() }
    }

    /// Leaves out what was on its way to an SD card that came out, or takes another one.
    pub fn leave_out(&mut self) -> Orders {
        if self.scene != Scene::Pulled {
            return Vec::new();
        }
        self.card = None;
        self.choose()
    }

    fn art_done(&mut self, report: ArtReport, shelf: Shelf, space: Option<Space>) -> Orders {
        let Some(card) = self.card.as_mut().filter(|card| card.art_comes()) else { return Vec::new() };
        card.shelf = shelf;
        card.space = space.or(card.space);
        let copying = card.behind.take().is_some();
        if !copying {
            card.work = Work::Resting;
            card.stopping = false;
        }
        card.art_waits = copying && !report.stopped.is_empty();
        // Nobody knows when the rest of it comes.
        if report.stopped.iter().any(|why| *why != Stopped::Cancelled) {
            card.without_art.clear();
        }
        let games = card.shelf.games.iter().filter(|g| g.art.have < g.art.of).count();
        let mut notice = None;
        for why in report.stopped {
            let next = match why {
                Stopped::Card(CardProblem::Gone) => return self.pulled(),
                // It was stopped for something else, so it is asked for again after that.
                Stopped::Cancelled => {
                    card.asked_for_art = false;
                    continue;
                }
                Stopped::SignIn | Stopped::Login(LoginProblem::NotInThisBuild) if !self.can_download => {
                    if self.seen_no_art {
                        continue;
                    }
                    Notice::NoArt
                }
                Stopped::SignIn => {
                    if self.seen_sign_in {
                        continue;
                    }
                    Notice::SignIn
                }
                Stopped::Login(LoginProblem::WrongLogin) => Notice::SignIn,
                Stopped::Login(LoginProblem::NoConnection) => Notice::Offline,
                Stopped::DayUsedUp(_) => Notice::Tomorrow { games: games.max(1) },
                why => Notice::Other(why.to_string()),
            };
            notice.get_or_insert(next);
        }
        card.notice = card.notice.take().or(notice);
        self.carry_on()
    }

    /// Stops what is being copied, and leaves out what was still to come.
    pub fn stop(&mut self) -> Orders {
        let Some(card) = &mut self.card else { return Vec::new() };
        if !matches!(card.work, Work::Copying { .. }) || card.stopping {
            return Vec::new();
        }
        card.queue.clear();
        card.stopping = true;
        vec![Order::StopAdding]
    }

    // ---- removing games

    /// Not in the middle of copying, nor when something else comes first.
    pub fn can_remove(&self) -> bool {
        self.can_start_over() && !self.closing && self.card.as_ref().is_some_and(|c| !c.stopping)
    }

    /// Picks a game to be removed, or lets go of it again. While any is picked, the shelf asks.
    pub fn pick_game(&mut self, key: &GameKey) {
        let can = self.can_remove();
        let Some(card) = self.card.as_mut().filter(|_| can) else { return };
        if card.picked.contains(key) {
            card.picked.retain(|picked| picked != key);
        } else if card.shelf.games.iter().any(|game| game.key == *key) {
            card.picked.push(key.clone());
        }
    }

    /// How many bytes the picked games take.
    pub fn picked_bytes(&self) -> u64 {
        let Some(card) = &self.card else { return 0 };
        card.shelf.games.iter().filter(|game| card.picked.contains(&game.key)).map(|game| game.bytes).sum()
    }

    /// Remove them.
    pub fn remove(&mut self) -> Orders {
        let can = self.can_remove();
        let Some(card) = self.card.as_mut().filter(|card| can && !card.picked.is_empty()) else { return Vec::new() };
        card.going = std::mem::take(&mut card.picked);
        self.first(Then::Remove)
    }

    fn removed(&mut self, report: RemoveReport, shelf: Shelf, space: Option<Space>) -> Orders {
        let Some(card) = working(&mut self.card) else { return Vec::new() };
        card.shelf = shelf;
        card.space = space.or(card.space);
        card.going.clear();
        card.added.retain(|key| !report.removed.contains(key));
        match report.stopped {
            Some(why) => self.interrupted(why),
            None => self.work_ended(),
        }
    }

    pub fn eject(&mut self) -> Orders {
        if self.card.as_ref().is_none_or(|c| matches!(c.work, Work::Copying { .. }) || !c.going.is_empty()) {
            return Vec::new();
        }
        self.over = None;
        self.scene = Scene::Ejecting;
        self.first(Then::Eject)
    }

    fn ejected(&mut self, end: Result<(), Problem>) -> Orders {
        let Some(card) = &self.card else { return Vec::new() };
        let (drive, games) = (card.drive.clone(), card.shelf.games.len());
        match end {
            Ok(()) => {
                // Even if it is not listed at this moment: a system may list it again after letting go of it, and what
                // was put in anew is told apart by its count.
                self.passed = Some(drive.id);
                self.card = None;
                self.scene = Scene::SendOff { games };
                Vec::new()
            }
            Err(Problem::CardGone) => {
                self.card = None;
                self.choose()
            }
            Err(problem) => self.fail(drive, Failure::Other, problem.to_string(), Again::Eject),
        }
    }

    /// Done with the one that was made.
    pub fn another(&mut self) -> Orders {
        self.choose()
    }

    pub fn update(&mut self) -> Orders {
        if !self.can_update() {
            return Vec::new();
        }
        self.over = None;
        self.scene = Scene::Shelf;
        self.first(Then::Update)
    }

    pub fn start_over(&mut self) -> Orders {
        if !self.can_start_over() {
            return Vec::new();
        }
        self.over = None;
        self.first(Then::Erase)
    }

    /// Not in the middle of copying or removing.
    pub fn can_start_over(&self) -> bool {
        let free = |c: &Card| matches!(c.work, Work::Resting | Work::Art { .. }) && c.going.is_empty();
        self.scene == Scene::Shelf && self.card.as_ref().is_some_and(free)
    }

    // ---- notices, signing in, closing

    pub fn notice_key(&mut self) -> Orders {
        let Some(card) = &mut self.card else { return Vec::new() };
        match card.notice.take() {
            Some(Notice::SignIn) => {
                self.over = Some(Over::SignIn { trouble: String::new(), asking: false });
                card.notice = Some(Notice::SignIn);
            }
            Some(Notice::Offline) => card.asked_for_art = false,
            Some(Notice::NoArt) => self.seen_no_art = true,
            Some(Notice::Full { .. }) if !card.refused.is_empty() => self.over = Some(Over::LeftOut),
            _ => {}
        }
        self.carry_on()
    }

    pub fn asking(&mut self) {
        self.over = Some(Over::SignIn { trouble: String::new(), asking: true });
    }

    fn signed_in(&mut self, end: Result<String, LoginProblem>) -> Orders {
        match end {
            Ok(name) => {
                self.login = Some(Some(name));
                if matches!(self.over, Some(Over::SignIn { .. })) {
                    self.over = None;
                }
                if let Some(card) = &mut self.card {
                    card.notice = card.notice.take().filter(|n| *n != Notice::SignIn);
                    (card.asked_for_art, card.art_waits) = (false, false);
                }
                self.carry_on()
            }
            Err(problem) => {
                if let Some(Over::SignIn { trouble, asking }) = &mut self.over {
                    (*trouble, *asking) = (problem.to_string(), false);
                }
                Vec::new()
            }
        }
    }

    pub fn sign_out(&mut self) -> Orders {
        self.login = Some(None);
        vec![Order::SignOut]
    }

    pub fn settings(&mut self) {
        self.over = Some(Over::Settings);
        self.report = Report::Resting;
    }

    /// Gathers what someone needs to help. The SD card may be one that did not open.
    pub fn report(&mut self) -> Orders {
        if self.report == Report::Saving {
            return Vec::new();
        }
        self.report = Report::Saving;
        let mut volumes = self.drives.iter().flat_map(|drive| &drive.volumes);
        vec![Order::Report(volumes.find(|v| v.name == GAMES_VOLUME).and_then(|v| v.mounted.clone()))]
    }

    pub fn see_left_out(&mut self) {
        self.over = Some(Over::LeftOut);
    }

    /// Closes what is on top.
    pub fn close_over(&mut self) {
        match self.over.take() {
            Some(Over::LeftOut) => self.card.iter_mut().for_each(|c| c.refused.clear()),
            Some(Over::SignIn { .. }) => {
                self.seen_sign_in = true;
                self.card.iter_mut().for_each(|c| c.notice = c.notice.take().filter(|n| *n != Notice::SignIn));
            }
            _ => {}
        }
    }

    pub fn escape(&mut self) -> Orders {
        if self.over.is_some() {
            self.close_over();
            return Vec::new();
        }
        if matches!(self.scene, Scene::Erase(_) | Scene::Shelf) { self.keep() } else { Vec::new() }
    }

    /// The window is to close. What is going on ends first, unless the person insists.
    pub fn close(&mut self) -> Orders {
        if self.closing || self.at_rest() {
            return vec![Order::Quit];
        }
        self.closing = true;
        match &mut self.scene {
            Scene::Making { stopping, .. } => *stopping = true,
            _ => self.card.iter_mut().for_each(|c| c.stopping = true),
        }
        vec![Order::Stop]
    }

    fn at_rest(&self) -> bool {
        (self.awaited || !matches!(self.scene, Scene::Making { .. } | Scene::Ejecting))
            && self.card.as_ref().is_none_or(|c| c.work == Work::Resting)
    }
}

impl Card {
    fn art_comes(&self) -> bool {
        self.behind.is_some() || matches!(self.work, Work::Art { .. })
    }
}

/// The open SD card, if what its work has to say still counts. After it came out, that is only an echo.
fn working(card: &mut Option<Card>) -> Option<&mut Card> {
    card.as_mut().filter(|card| card.work != Work::Resting)
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;
