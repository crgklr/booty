//! What the window works against. `Display` of every problem is a plain sentence that can be shown as it is.

use crate::Login;
use booty_library::{Game, GameKey, ScanStep, System};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// One opened SD card. The real one is `Card`; [`crate::pretend::Card`] acts it out.
///
/// Calls may come from any thread. `add` and `fetch_art` can go on at the same time. Two of the same wait for one
/// another, and `scan` and `remove` wait for both; the rest never wait.
/// `step` is always called on the thread that made the call.
pub trait Outfit: Send + Sync {
    /// The drive's folder, as given to `open`.
    fn folder(&self) -> &Path;

    /// What is on it as of the last `scan`, `add`, `remove` or `fetch_art`. From memory. Empty before the first scan.
    fn shelf(&self) -> Shelf;

    fn space(&self) -> Result<Space, CardProblem>;

    /// Looks at the games and their art. Files put there by hand are found too.
    fn scan(&self, cancel: &Cancel, step: &mut dyn FnMut(ScanStep)) -> Result<Shelf, Stopped>;

    /// Copies games in from files, folders and zip files. The originals are only read.
    /// One bad file never stops the rest: see [`AddReport::refused`].
    fn add(&self, dropped: &[PathBuf], cancel: &Cancel, step: &mut dyn FnMut(AddStep)) -> AddReport;

    /// Deletes these games: every file of each, and the art that no other game on the SD card shows. Nothing brings
    /// them back, so ask first. Each goes whole or not at all, and cancelling stops before the next one.
    fn remove(&self, games: &[GameKey], cancel: &Cancel, step: &mut dyn FnMut(Removing)) -> RemoveReport;

    /// Downloads what the games on the SD card lack, and nothing for other games. What is there already is kept,
    /// so calling it again carries on where it stopped. Without a login only the pictures from IGDB come.
    fn fetch_art(&self, login: Option<&Login>, cancel: &Cancel, step: &mut dyn FnMut(ArtStep)) -> ArtReport;
}

/// ScreenScraper, apart from any SD card.
pub trait Site: Send + Sync {
    /// Whether this build can ask ScreenScraper at all. When not, say so instead of offering to sign in.
    fn can_download(&self) -> bool;

    /// Checks a login and gives what is left for today. Costs one request.
    fn sign_in(&self, login: &Login) -> Result<Account, LoginProblem>;
}

/// Stops long work soon after `cancel()`. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

// ---- what is on it

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shelf {
    /// In Booty's own order.
    pub games: Vec<CardGame>,
    /// Things in the Games folder that are not game files, by name. Left alone.
    pub skipped: Vec<String>,
    /// What all games together still lack. A picture two games share counts once.
    pub wanted: ArtWanted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardGame {
    pub key: GameKey,
    pub title: String,
    /// `None` only for a file Booty does not know and that does not say.
    pub system: Option<System>,
    /// Booty knows this game, so it has a page and art. If not, it is shown under its filename and still plays.
    pub known: bool,
    /// Every file of this game is damaged. The Pi will not send it.
    pub damaged: bool,
    /// The same game as the door gets it: colors, titles, pictures. Pictures are `None` until they are on the SD card.
    pub look: Game,
    /// Inside the Games folder, the one in use first.
    pub files: Vec<String>,
    pub bytes: u64,
    pub art: GameArt,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameArt {
    /// Files there, and files the catalog names.
    pub have: usize,
    pub of: usize,
    /// The gameplay video is there. `None`: nobody has one.
    pub video: Option<bool>,
    /// A picture to show for this game, if one is there already.
    pub picture: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtWanted {
    pub files: usize,
    pub bytes: u64,
    /// How many of the files are ScreenScraper's. Each costs one of the day's requests.
    pub from_screenscraper: usize,
}

// ---- adding games

#[derive(Debug, Clone, PartialEq)]
pub enum AddStep {
    /// Looking through folders and zip files. `found` game files so far.
    Looking { found: usize },
    /// All of them, in the order they are copied: what each is called until it has been read.
    Found(Vec<String>),
    /// `done` files are finished. This one is being read to see what it is.
    Reading { file: String, done: usize, of: usize },
    /// `written` counts over all files, and so does `total`, which can grow or shrink a little on the way.
    Copying { title: String, done: usize, of: usize, written: u64, total: u64 },
    /// Reading back what was written.
    Checking { title: String, done: usize, of: usize },
    /// This one is on the SD card.
    Added(Added),
    /// This one is not.
    Refused(Dropped),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AddReport {
    pub added: Vec<Added>,
    pub refused: Vec<Dropped>,
    /// Why it ended early. What is in `added` is safely there.
    pub stopped: Option<Stopped>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    /// What was dropped: a filename, or `name.zip: file.bin`.
    pub from: String,
    pub key: GameKey,
    pub title: String,
    pub system: Option<System>,
    /// False: a real game file, but not one Booty knows. Say so. It goes under its filename and gets no art.
    pub known: bool,
    /// Its name in the Games folder.
    pub file: String,
    /// Another file of the same game was there already and still is.
    pub another_version: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    pub from: String,
    pub why: Refused,
}

/// Why one file was not added.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("It is already on the SD card as {title}.")]
    AlreadyThere { title: String },
    #[error("Booty does not recognize this file as a game.")]
    NotAGame,
    /// `title` when it is known what it should be.
    #[error("This file is damaged. Try another copy.")]
    Damaged { title: Option<String> },
    #[error("It needs {} and the SD card has {} left.", size(*.needs), size(*.free))]
    TooBig { title: String, needs: u64, free: u64 },
    #[error("Booty cannot open this kind of file. Unpack it first, then drop what is inside.")]
    PackedOtherwise,
    #[error("The zip file is damaged or has a password.")]
    BadZip,
    #[error("There are no games in it.")]
    Empty,
    #[error("This file could not be read from your computer.")]
    Unreadable,
    #[error("It is not on this computer. Copy it here first, then drop the copy.")]
    Elsewhere,
}

// ---- removing games

/// This one is going now, after `done` others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removing {
    pub title: String,
    pub done: usize,
    pub of: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoveReport {
    pub removed: Vec<GameKey>,
    /// Why it ended early. The games that are not in `removed` are as they were.
    pub stopped: Option<Stopped>,
}

// ---- art

#[derive(Debug, Clone, PartialEq)]
pub enum ArtStep {
    /// Called often while a file comes in.
    Coming { title: String, done: usize, of: usize, bytes: u64, total: u64 },
    /// One file is there and right. Pictures of all games come first, then the videos.
    Got { key: GameKey, file: ArtFile, path: PathBuf },
    /// Everything this game will get is there.
    GameDone { key: GameKey },
    /// ScreenScraper asked for a pause. Work goes on by itself.
    Waiting { seconds: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtFile {
    Picture,
    Video,
    /// The first picture of the video, made here from the video itself.
    Still,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtReport {
    pub got: usize,
    pub bytes: u64,
    /// Files that will not come, and why. The app looks finished without them.
    pub without: Vec<(String, ArtProblem)>,
    /// Why some files were not tried. Call again to carry on.
    pub stopped: Vec<Stopped>,
    /// What is still lacking now.
    pub wanted: ArtWanted,
    pub account: Option<Account>,
}

/// Why one file did not come. The others went on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ArtProblem {
    #[error("The site no longer has this file.")]
    Gone,
    /// The site has another file under this name now, and it does not fit what the catalog says about it.
    #[error("The site has changed this file. A newer Booty will know it.")]
    Changed,
    #[error("This file kept arriving damaged.")]
    Damaged,
    /// Other files of the same site came. It is asked for again when the SD card is opened next.
    #[error("The site did not answer for this file.")]
    NoAnswer,
}

/// Where a person stands with ScreenScraper today.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Account {
    /// Downloads at once.
    pub threads: u32,
    pub used_today: u32,
    pub per_day: u32,
    pub per_minute: Option<u32>,
}

impl Account {
    pub fn left(&self) -> u32 {
        self.per_day.saturating_sub(self.used_today)
    }
}

// ---- what can go wrong

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenProblem {
    #[error("This is not a Booty SD card. It has no Games folder.")]
    NotBooty,
    #[error(transparent)]
    Card(#[from] CardProblem),
    /// Booty's own files are missing or broken. The text is for the log.
    #[error("Part of this app is missing. Install it again.")]
    Catalog(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CardProblem {
    #[error("The SD card is gone. Reconnect it to carry on.")]
    Gone,
    #[error("The SD card is full.")]
    Full,
    #[error("The SD card is locked. Slide the small switch on its side, then reconnect it.")]
    ReadOnly,
    /// The text is for the log.
    #[error("The SD card is not working right. Try another one.")]
    Failing(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoginProblem {
    #[error("This copy is only for testing. It cannot sign in to ScreenScraper.")]
    NotInThisBuild,
    #[error("ScreenScraper does not know this name and password.")]
    WrongLogin,
    #[error("ScreenScraper is closed right now. Try again later.")]
    Closed,
    /// Nothing a person can do. A newer version may help.
    #[error("ScreenScraper turned this version of Booty away. Look for a newer one.")]
    TurnedAway,
    #[error("No connection. Check that this computer is online.")]
    NoConnection,
    #[error("ScreenScraper gave an answer Booty does not understand. Try again later.")]
    Strange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// All requests of the day are used.
    Requests,
    /// Too many requests today for things that are not there.
    Misses,
}

/// Why long work ended early. What was finished by then is kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Stopped {
    #[error("Stopped.")]
    Cancelled,
    #[error(transparent)]
    Card(#[from] CardProblem),
    #[error(transparent)]
    Login(#[from] LoginProblem),
    /// No login was given and ScreenScraper has files these games lack.
    #[error("Sign in to ScreenScraper to get the rest.")]
    SignIn,
    #[error("That was all ScreenScraper gives you for today. The rest can come tomorrow.")]
    DayUsedUp(Limit),
}

/// `25 MB`, `1.2 GB`, in the units SD cards are sold in. For the window too, so that sizes look the same everywhere.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => "under 1 MB".into(),
        1_000_000..1_000_000_000 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{}.{} GB", bytes / 1_000_000_000, bytes % 1_000_000_000 / 100_000_000),
    }
}
