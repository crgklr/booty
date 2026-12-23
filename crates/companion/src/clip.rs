//! The gameplay video of the game that is open.
//!
//! It plays on threads of its own (`booty_outfit::play`). The newest picture waits here for the window to draw it, so a
//! window that is slow for a moment leaves pictures out instead of falling behind.

use booty_outfit::{GameKey, play::Playing};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

/// Which part of which file.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub key: GameKey,
    pub path: PathBuf,
    pub start: Duration,
    pub end: Duration,
}

type Newest = Arc<Mutex<Option<SharedPixelBuffer<Rgba8Pixel>>>>;

struct Now {
    what: Wanted,
    playing: Playing,
    newest: Newest,
}

#[derive(Default)]
pub struct Clip {
    now: Option<Now>,
    /// Each still has its file open for a moment.
    leaving: Vec<JoinHandle<()>>,
}

impl Clip {
    /// Plays this and nothing else. `arrived` is called from another thread when there is a picture to take.
    pub fn play(&mut self, wanted: Option<Wanted>, arrived: impl Fn() + Send + 'static) {
        if self.now.as_ref().map(|now| &now.what) == wanted.as_ref() {
            return;
        }
        self.leaving.retain(|reader| !reader.is_finished());
        self.leaving.extend(self.now.take().and_then(|now| now.playing.stop()));
        self.now = wanted.map(|what| {
            let newest = Newest::default();
            let give = newest.clone();
            let playing = Playing::start(what.path.clone(), what.start, what.end, move |frame| {
                let picture = SharedPixelBuffer::clone_from_slice(&frame.pixels, frame.width, frame.height);
                let before = give.lock().unwrap_or_else(PoisonError::into_inner).replace(picture);
                if before.is_none() {
                    arrived();
                }
            });
            Now { what, playing, newest }
        });
    }

    /// The newest picture, and whose it is.
    pub fn take(&self) -> Option<(&GameKey, slint::Image)> {
        let now = self.now.as_ref()?;
        let picture = now.newest.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        Some((&now.what.key, slint::Image::from_rgba8(picture)))
    }

    /// Stops. The files are closed when all of these have ended.
    pub fn let_go(&mut self) -> Vec<JoinHandle<()>> {
        self.play(None, || ());
        std::mem::take(&mut self.leaving)
    }
}
