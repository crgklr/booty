//! The order of things on a real computer, the same on all three systems.

use crate::{
    Card, Download, Drive, DriveId, Problem, Refusal, Stage, System, drive::GAMES_VOLUME, file, fit::Fitted,
    job::Reporter, update,
};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, TryLockError},
    thread,
    time::{Duration, Instant},
};

/// A drive that is there, and why it must not be written, if so. Only those without a reason are ever shown.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub drive: Drive,
    pub refused: Option<Refusal>,
}

/// A Mac gives up opening a drive after 20 seconds and tries again, and a slow one takes 12 for the largest SD cards. So
/// this is several tries.
const OPENING: Duration = Duration::from_secs(90);

/// What differs from system to system.
pub(crate) trait Computer: Send + Sync {
    /// Every drive with something in it, the computer's own included.
    fn found(&self) -> Result<Vec<Found>, Problem>;
    /// Changes when drives or what is open on them may have changed. `None` if asking for the drives is as quick.
    fn sign(&self) -> Option<String> {
        None
    }
    /// Closes the drive's volumes, asks for permission, opens the drive, makes sure with [`right_drive`] that what is
    /// open is what was picked, and writes.
    fn write(&self, id: &DriveId, image: &Path, fitted: &Fitted, report: &mut Reporter) -> Result<(), Problem>;
    /// Opens a volume and says where.
    fn mount(&self, drive: &Drive, volume: usize) -> Result<PathBuf, Problem>;
    fn eject(&self, drive: &Drive) -> Result<(), Problem>;
}

/// The last word before anything is written: `now` is what is known of the drive that was opened.
pub(crate) fn right_drive(picked: &DriveId, now: Option<Found>) -> Result<Drive, Problem> {
    let now = now.ok_or(Problem::CardGone)?;
    if let Some(refusal) = now.refused {
        return Err(Problem::Refused(refusal));
    }
    if now.drive.id == *picked { Ok(now.drive) } else { Err(Problem::CardChanged) }
}

pub(crate) struct Real<C> {
    pub computer: C,
    /// Where files from the web are kept.
    pub downloads: PathBuf,
    pub working: Mutex<()>,
}

impl<C: Computer> Real<C> {
    fn find(&self, id: &DriveId) -> Result<Drive, Problem> {
        right_drive(id, self.computer.found()?.into_iter().find(|f| f.drive.id.path == id.path))
    }

    fn one_at_a_time<T>(&self, work: impl FnOnce() -> Result<T, Problem>) -> Result<T, Problem> {
        let _working = match self.working.try_lock() {
            Err(TryLockError::WouldBlock) => return Err(Problem::Busy),
            Ok(guard) => guard,
            // It guards no data.
            Err(TryLockError::Poisoned(guard)) => guard.into_inner(),
        };
        work()
    }

    fn open_games(&self, id: &DriveId) -> Result<Card, Problem> {
        let drive = self.find(id)?;
        let volume = drive.volumes.iter().position(|v| v.name == GAMES_VOLUME).ok_or(Problem::NotBooty)?;
        let games_drive = match &drive.volumes[volume].mounted {
            Some(place) => place.clone(),
            None => self.computer.mount(&drive, volume)?,
        };
        Ok(Card { drive: drive.id, games_drive })
    }

    /// The system needs a moment to see what is on the SD card now. Its count may have changed with that.
    fn open_new(&self, id: &DriveId) -> Result<Card, Problem> {
        let start = Instant::now();
        let mut last_there = start;
        let same = |now: &DriveId| {
            (&now.path, now.size, &now.model, &now.serial) == (&id.path, id.size, &id.model, &id.serial)
        };
        loop {
            if let Some(drive) = self.drives()?.into_iter().find(|drive| same(&drive.id)) {
                if let Ok(card) = self.open_games(&drive.id)
                    && card.games().is_dir()
                {
                    return Ok(card);
                }
                // Opening it can take the system long, and that does not mean it was removed.
                last_there = Instant::now();
            }
            // It may be away for a moment while the system looks at it.
            if last_there.elapsed() > Duration::from_secs(5) {
                return Err(Problem::CardGone);
            }
            if start.elapsed() > OPENING {
                return Err(Problem::NotOpened);
            }
            thread::sleep(Duration::from_millis(500));
        }
    }
}

impl<C: Computer> System for Real<C> {
    fn drives(&self) -> Result<Vec<Drive>, Problem> {
        Ok(self.computer.found()?.into_iter().filter(|f| f.refused.is_none()).map(|f| f.drive).collect())
    }

    fn sign(&self) -> Option<String> {
        self.computer.sign()
    }

    fn make(&self, id: &DriveId, image: &Download, report: &mut Reporter) -> Result<Card, Problem> {
        self.one_at_a_time(|| {
            // Said now and not after a long download. It is all looked at again when the drive is open.
            self.find(id)?;
            let path = file::get(image, &self.downloads, report)?;
            let fitted = file::check(&path, image.sha256, report)
                .and_then(|()| file::look_inside(&path, id.size, report))
                .inspect_err(|problem| file::drop_damaged(image, &path, problem))?;
            self.find(id)?;
            report.at(Stage::Asking, 0, 0)?;
            self.computer.write(id, &path, &fitted, report)?;
            report.at(Stage::Opening, 0, 0)?;
            self.open_new(id)
        })
    }

    fn card(&self, id: &DriveId) -> Result<Card, Problem> {
        self.open_games(id)
    }

    fn update(&self, card: &Card, new: &Download, report: &mut Reporter) -> Result<Card, Problem> {
        self.one_at_a_time(|| {
            let name = update::name(&new.from)?;
            let path = file::get(new, &self.downloads, report)?;
            file::check(&path, new.sha256, report).inspect_err(|p| file::drop_damaged(new, &path, p))?;
            // It may have been closed and opened somewhere else since.
            let card = self.open_games(&card.drive)?;
            update::copy(&path, &card.games_drive, &name, report)?;
            Ok(card)
        })
    }

    fn eject(&self, id: &DriveId) -> Result<(), Problem> {
        self.one_at_a_time(|| self.computer.eject(&self.find(id)?))
    }
}
