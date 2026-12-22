//! Where a game becomes the bytes that are sent. The service knows only these traits; unlocks, patches and
//! settings live behind them.

use booty_proto::{Cabinet, FailedOption, Game, Problem, Region};
use booty_rom::{Extras, PrepareError, Wish, header};
use std::{
    fs::{self, File},
    io::{self, Read, Seek},
};

pub trait Prepare: Send + Sync {
    /// A quick look before anything starts: the size of the file, or why it cannot be sent.
    fn look(&self, game: &Game) -> Result<u64, Problem>;

    /// Apply everything `game` asks for, for this cabinet. Never changes the file. Checks `canceled` now and then, and when it says
    /// yes may return any error.
    fn prepare(&self, game: &Game, cabinet: &Cabinet, canceled: &dyn Fn() -> bool) -> Result<Box<dyn Image>, Problem>;
}

/// A game ready to send.
pub trait Image: Send {
    fn size(&self) -> u64;
    /// The game from its start. Called again for a second try.
    fn open(&mut self) -> io::Result<Box<dyn Read + '_>>;
}

pub fn file_problem(error: &io::Error) -> Problem {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Problem::FileMissing,
        _ => Problem::FileDamaged,
    }
}

/// Game files, with `crates/rom` laying the changes over them while they are read.
pub struct GameFiles;

impl GameFiles {
    fn open(game: &Game) -> Result<(File, u64), Problem> {
        // Asking first keeps a pipe or device from holding up the open.
        let data = fs::metadata(&game.file).map_err(|error| file_problem(&error))?;
        if !data.is_file() || data.len() == 0 {
            return Err(Problem::FileDamaged);
        }
        let file = File::open(&game.file).map_err(|error| file_problem(&error))?;
        Ok((file, data.len()))
    }
}

impl Prepare for GameFiles {
    fn look(&self, game: &Game) -> Result<u64, Problem> {
        GameFiles::open(game).map(|(_, size)| size)
    }

    fn prepare(&self, game: &Game, cabinet: &Cabinet, canceled: &dyn Fn() -> bool) -> Result<Box<dyn Image>, Problem> {
        let (mut file, _) = GameFiles::open(game)?;
        let label = booty_rom::identify(&mut file).map_err(|error| file_problem(&error))?;
        let options = &game.options;
        let wanted = Extras {
            unlock: options.unlock,
            free_play: options.free_play,
            mute: options.mute_attract,
            region: region(cabinet.region),
            settings: options.settings.clone(),
        };
        let plan = booty_rom::plan(&label, &wanted).map_err(|error| {
            log::warn!("{:?}: {error}", game.title);
            Problem::UnlockFailed
        })?;
        if canceled() {
            return Err(Problem::Other { detail: "canceled".into() });
        }
        let image = booty_rom::prepare(file, &plan.request).map_err(|error| {
            log::warn!("{:?}: {error}", game.title);
            match &error {
                PrepareError::File(booty_rom::Error::Io(error)) => file_problem(error),
                PrepareError::File(_) => Problem::FileDamaged,
                _ => match plan.unmet(&error) {
                    Some(Wish::Unlock) => Problem::UnlockFailed,
                    Some(Wish::FreePlay) => Problem::OptionFailed { option: FailedOption::FreePlay },
                    Some(Wish::Mute) => Problem::OptionFailed { option: FailedOption::MuteAttract },
                    Some(Wish::Setting(name)) => Problem::OptionFailed { option: FailedOption::Setting { name } },
                    None => Problem::Other { detail: error.to_string() },
                },
            }
        })?;
        for (patch, outcome) in image.patches() {
            log::info!("{:?}: {patch}: {outcome:?}", game.title);
        }
        Ok(Box::new(image))
    }
}

fn region(region: Region) -> header::Region {
    match region {
        Region::Japan => header::Region::Japan,
        Region::Usa => header::Region::Usa,
        Region::Export => header::Region::Export,
        Region::Korea => header::Region::Korea,
        Region::Australia => header::Region::Australia,
    }
}

impl Image for booty_rom::Image<File> {
    fn size(&self) -> u64 {
        self.len()
    }

    fn open(&mut self) -> io::Result<Box<dyn Read + '_>> {
        self.rewind()?;
        Ok(Box::new(self))
    }
}
