//! A computer that is not there: pretend drives, for building and testing the window. Nothing real is read or written,
//! except in a folder it is given.

use crate::{
    Card, CardMaker, Download, Drive, DriveId, Problem, Source, Stage, System, Volume,
    drive::{GAMES_VOLUME, START_VOLUME, VERSION_FILE},
    job::Reporter,
};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

const GB: u64 = 1_000_000_000;
const IMAGE: u64 = 1_487_000_000;
const UPDATE: u64 = 20_000_000;

/// Pretend drives that can be put in and taken out while the window runs.
#[derive(Clone)]
pub struct Pretend {
    inner: Arc<Inner>,
}

struct Inner {
    folder: PathBuf,
    stage_time: Duration,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    drives: Vec<Drive>,
    inserted: u64,
    fail: Option<(Stage, f32, Problem)>,
}

impl Pretend {
    /// Finished SD cards get a real BOOTY GAMES folder under `folder`, so games can be copied there. Each stage of the
    /// work takes `stage_time`.
    pub fn new(folder: impl Into<PathBuf>, stage_time: Duration) -> Self {
        Self { inner: Arc::new(Inner { folder: folder.into(), stage_time, state: Mutex::default() }) }
    }

    pub fn maker(&self) -> CardMaker {
        CardMaker { system: self.inner.clone() }
    }

    /// Puts in an SD card that has never been Booty's.
    pub fn insert(&self, name: &str, gigabytes: u64) -> DriveId {
        self.add(name, gigabytes, vec![Volume { name: "UNTITLED".into(), mounted: None }])
    }

    /// Puts in an SD card that is Booty's already.
    pub fn insert_booty(&self, name: &str, gigabytes: u64) -> DriveId {
        self.add(name, gigabytes, booty_volumes())
    }

    /// Which Booty [`Card::version`] says is on this SD card.
    pub fn set_version(&self, drive: &DriveId, version: &str) {
        let folder = self.inner.games_drive(drive);
        // Folders this program just made: if it fails, the version is not there and the window's test says so.
        let _ = fs::create_dir_all(&folder).and_then(|()| fs::write(folder.join(VERSION_FILE), version));
    }

    fn add(&self, name: &str, gigabytes: u64, volumes: Vec<Volume>) -> DriveId {
        let mut state = self.inner.state();
        state.inserted += 1;
        let insertion = state.inserted;
        let id = DriveId {
            path: format!("/pretend/{insertion}").into(),
            size: gigabytes * GB,
            model: name.into(),
            serial: String::new(),
            insertion,
        };
        state.drives.push(Drive { id: id.clone(), name: name.into(), volumes });
        id
    }

    /// Takes an SD card out. Work on it ends with [`Problem::CardGone`].
    pub fn remove(&self, drive: &DriveId) {
        self.inner.state().drives.retain(|d| d.id != *drive);
    }

    /// The next piece of work stops with this problem when it is `share` (0 to 1) through `stage`.
    pub fn fail(&self, stage: Stage, share: f32, problem: Problem) {
        self.inner.state().fail = Some((stage, share, problem));
    }
}

fn booty_volumes() -> Vec<Volume> {
    [START_VOLUME, GAMES_VOLUME].map(|name| Volume { name: name.into(), mounted: None }).into()
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn games_drive(&self, id: &DriveId) -> PathBuf {
        self.folder.join(id.insertion.to_string()).join(GAMES_VOLUME)
    }

    fn run(&self, drive: &DriveId, stages: &[(Stage, u64)], report: &mut Reporter) -> Result<(), Problem> {
        const STEPS: u32 = 50;
        for &(stage, total) in stages {
            for step in 0..=STEPS {
                report.at(stage, total * u64::from(step) / u64::from(STEPS), total)?;
                {
                    let mut state = self.state();
                    if !state.drives.iter().any(|d| d.id == *drive) {
                        return Err(Problem::CardGone);
                    }
                    let share = step as f32 / STEPS as f32;
                    if let Some((.., problem)) = state.fail.take_if(|(at, from, _)| *at == stage && share >= *from) {
                        return Err(problem);
                    }
                }
                thread::sleep(self.stage_time / STEPS);
            }
        }
        Ok(())
    }

    fn set_volumes(&self, id: &DriveId, volumes: Vec<Volume>) {
        if let Some(drive) = self.state().drives.iter_mut().find(|d| d.id == *id) {
            drive.volumes = volumes;
        }
    }
}

impl System for Inner {
    fn drives(&self) -> Result<Vec<Drive>, Problem> {
        Ok(self.state().drives.clone())
    }

    fn make(&self, id: &DriveId, image: &Download, report: &mut Reporter) -> Result<Card, Problem> {
        if matches!(image.from, Source::Web(_)) {
            self.run(id, &[(Stage::Downloading, IMAGE / 5)], report)?;
        }
        self.run(id, &[(Stage::CheckingFile, IMAGE)], report)?;
        if id.size < IMAGE {
            return Err(Problem::TooSmall { need: IMAGE, have: id.size });
        }
        self.run(id, &[(Stage::Asking, 0)], report)?;
        self.set_volumes(id, Vec::new());
        self.run(id, &[(Stage::Writing, IMAGE), (Stage::CheckingCard, IMAGE), (Stage::Opening, 0)], report)?;
        self.set_volumes(id, booty_volumes());
        self.card(id)
    }

    fn card(&self, id: &DriveId) -> Result<Card, Problem> {
        let games_drive = self.games_drive(id);
        let mut state = self.state();
        let drive = state.drives.iter_mut().find(|d| d.id == *id).ok_or(Problem::CardGone)?;
        if !drive.is_booty() {
            return Err(Problem::NotBooty);
        }
        for folder in ["Games", "Art"] {
            fs::create_dir_all(games_drive.join(folder)).map_err(|e| Problem::WriteFailed(e.to_string()))?;
        }
        for volume in drive.volumes.iter_mut().filter(|v| v.name == GAMES_VOLUME) {
            volume.mounted = Some(games_drive.clone());
        }
        Ok(Card { drive: id.clone(), games_drive })
    }

    fn update(&self, card: &Card, update: &Download, report: &mut Reporter) -> Result<Card, Problem> {
        if matches!(update.from, Source::Web(_)) {
            self.run(&card.drive, &[(Stage::Downloading, UPDATE)], report)?;
        }
        let stages = [Stage::CheckingFile, Stage::Writing, Stage::CheckingCard].map(|stage| (stage, UPDATE));
        self.run(&card.drive, &stages, report)?;
        Ok(card.clone())
    }

    fn eject(&self, drive: &DriveId) -> Result<(), Problem> {
        let mut state = self.state();
        let before = state.drives.len();
        state.drives.retain(|d| d.id != *drive);
        if state.drives.len() == before { Err(Problem::CardGone) } else { Ok(()) }
    }
}
