//! Where a game becomes the bytes that are sent. The service knows only these traits; unlocks, patches and
//! settings live behind them.

use booty_proto::{Game, Problem};
use std::{
    fs::File,
    io::{self, Read, Seek},
};

pub trait Prepare: Send + Sync {
    /// A quick look before anything starts: the size of the file, or why it cannot be sent.
    fn look(&self, game: &Game) -> Result<u64, Problem>;

    /// Apply everything `game` asks for. Never changes the file. Checks `canceled` now and then, and when it says
    /// yes may return any error.
    fn prepare(&self, game: &Game, canceled: &dyn Fn() -> bool) -> Result<Box<dyn Image>, Problem>;
}

/// A game ready to send.
pub trait Image: Send {
    fn size(&self) -> u64;
    /// The game from its start. Called again for a second try.
    fn open(&mut self) -> io::Result<Box<dyn Read + '_>>;
}

/// Sends a file as it is, and refuses what it cannot do.
pub struct PlainFiles;

pub struct PlainImage {
    file: File,
    size: u64,
}

pub fn file_problem(error: &io::Error) -> Problem {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Problem::FileMissing,
        _ => Problem::FileDamaged,
    }
}

impl PlainImage {
    pub fn open(game: &Game) -> Result<Self, Problem> {
        // Asking first keeps a pipe or device from holding up the open.
        let data = std::fs::metadata(&game.file).map_err(|error| file_problem(&error))?;
        if !data.is_file() || data.len() == 0 {
            return Err(Problem::FileDamaged);
        }
        let file = File::open(&game.file).map_err(|error| file_problem(&error))?;
        Ok(PlainImage { file, size: data.len() })
    }
}

impl Prepare for PlainFiles {
    fn look(&self, game: &Game) -> Result<u64, Problem> {
        PlainImage::open(game).map(|image| image.size)
    }

    fn prepare(&self, game: &Game, _: &dyn Fn() -> bool) -> Result<Box<dyn Image>, Problem> {
        let options = &game.options;
        if options.unlock {
            return Err(Problem::UnlockFailed);
        }
        if options.free_play || options.mute_attract || !options.settings.is_empty() {
            return Err(Problem::Other { detail: "settings cannot be applied to a plain file".into() });
        }
        Ok(Box::new(PlainImage::open(game)?))
    }
}

impl Image for PlainImage {
    fn size(&self) -> u64 {
        self.size
    }

    fn open(&mut self) -> io::Result<Box<dyn Read + '_>> {
        self.file.rewind()?;
        Ok(Box::new(&self.file))
    }
}
