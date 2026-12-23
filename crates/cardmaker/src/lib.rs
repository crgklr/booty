//! Makes Booty SD cards: finds SD cards, writes and checks an image, updates an SD card, ejects. No screens.
//!
//! ```no_run
//! # use booty_cardmaker::*;
//! # fn main() -> Result<(), Problem> {
//! let maker = pretend::Pretend::new("/tmp/pretend", std::time::Duration::from_secs(5)).maker();
//! let drive = maker.drives()?.remove(0); // the one the person picked
//! let image = Download { from: Source::File("booty-0.1.0.img.xz".into()), sha256: "00".repeat(32).parse()? };
//! let job = maker.make(&drive, image, |event| match event {
//!     Event::Progress(p) => println!("{:?} {:.0}%", p.stage, p.share() * 100.0),
//!     Event::Finished(Ok(card)) => println!("copy games to {}", card.games().display()),
//!     Event::Finished(Err(problem)) => println!("{problem}"),
//! });
//! # job.cancel();
//! # Ok(()) }
//! ```
//!
//! Every method may wait for the computer's disks, so none belongs on the drawing thread, except [`CardMaker::make`],
//! [`CardMaker::update`] and [`CardMaker::watch`], which return at once and call back from a thread of their own.
//!
//! # What mounts after writing
//!
//! A finished [`CardMaker::make`] has already opened the games drive, so games can be copied at once:
//!
//! | | BOOTY GAMES | PI-SYSTEM |
//! |---|---|---|
//! | Linux | `/run/media/<user>/BOOTY GAMES` (`/media/...` on some systems) | if the desktop opens drives by itself |
//! | macOS | `/Volumes/BOOTY GAMES` | `/Volumes/PI-SYSTEM` |
//! | Windows | a drive letter, `E:\` or later | another letter |
//!
//! A number may follow the name if another drive has it already. Use [`Card::games_drive`], never a fixed path. The
//! drive is 12 GB until its first start in a Pi, which makes it fill the SD card.

mod drive;
mod job;
pub mod pretend;
mod problem;

pub use drive::{Card, Drive, DriveId, Volume};
pub use job::{Download, Event, Job, Progress, Sha256, Source, Stage, Watch};
pub use problem::{Problem, Refusal};

use job::Reporter;
use std::sync::Arc;

/// Does the work on one kind of computer, or pretends to.
trait System: Send + Sync {
    fn drives(&self) -> Result<Vec<Drive>, Problem>;
    fn make(&self, drive: &DriveId, image: &Download, report: &mut Reporter) -> Result<Card, Problem>;
    fn card(&self, drive: &DriveId) -> Result<Card, Problem>;
    fn update(&self, card: &Card, update: &Download, report: &mut Reporter) -> Result<Card, Problem>;
    fn eject(&self, drive: &DriveId) -> Result<(), Problem>;
}

#[derive(Clone)]
pub struct CardMaker {
    system: Arc<dyn System>,
}

impl CardMaker {
    /// The drives an SD card can be made on, now. Never one that is not removable or that the computer runs from.
    pub fn drives(&self) -> Result<Vec<Drive>, Problem> {
        self.system.drives()
    }

    /// Calls back with the drives now, and again each time an SD card is put in, taken out, opened or closed. Stops
    /// when the [`Watch`] is dropped.
    pub fn watch(&self, on_change: impl FnMut(Result<Vec<Drive>, Problem>) + Send + 'static) -> Watch {
        job::watch(self.system.clone(), on_change)
    }

    /// ERASES the drive, favorites and games included, and makes it a Booty SD card. Ask first. The system may ask for
    /// a password. The last event is always [`Event::Finished`].
    pub fn make(&self, drive: &Drive, image: Download, on_event: impl FnMut(Event) + Send + 'static) -> Job {
        let (system, drive) = (self.system.clone(), drive.id.clone());
        job::start(on_event, move |report| system.make(&drive, &image, report))
    }

    /// Opens the games drive of what already is a Booty SD card; see [`Drive::is_booty`].
    pub fn card(&self, drive: &Drive) -> Result<Card, Problem> {
        self.system.card(&drive.id)
    }

    /// Puts a `.booty` file on the SD card, for the Pi to take at its next start. Games, art and favorites stay.
    pub fn update(&self, card: &Card, update: Download, on_event: impl FnMut(Event) + Send + 'static) -> Job {
        let (system, card) = (self.system.clone(), card.clone());
        job::start(on_event, move |report| system.update(&card, &update, report))
    }

    /// Finishes all writing and closes the drive, so the SD card can be taken out.
    pub fn eject(&self, drive: &DriveId) -> Result<(), Problem> {
        self.system.eject(drive)
    }
}
