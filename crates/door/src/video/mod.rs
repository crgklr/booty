//! Gameplay clips: silent, looping, one at a time.
//!
//! [`Player`] is the whole interface. Behind it, decoding is done by the Pi's video hardware when GStreamer
//! offers it and by the processor when not, and the pictures reach the screen as graphics textures when the
//! screen's own graphics context can be shared, or as pixels when it cannot. The rest of the door never knows
//! which. All of the work happens on GStreamer's threads and one worker of ours.
//!
//! `BOOTY_VIDEO` turns parts of it off, to compare: `software` never uses the video hardware, `pixels` never
//! shares textures, and `none` plays nothing.

mod pipeline;
mod texture;

use pipeline::{Order, Worker};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
pub use texture::Shared;

/// Call once, before anything else here, away from the drawing thread: the first time ever it takes seconds.
pub fn prepare() -> anyhow::Result<()> {
    Ok(gstreamer::init()?)
}

/// The part of a file to play: from its first full picture to its last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub path: PathBuf,
    pub start: Duration,
    pub end: Duration,
}

/// What to play and how large it will be shown, in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// Played in order, then again from the first. One clip loops without a seam.
    pub clips: Vec<Clip>,
    pub width: u32,
    pub height: u32,
}

/// A frame waiting to be drawn.
enum Waiting {
    Pixels(slint::SharedPixelBuffer<slint::Rgba8Pixel>),
    Texture(texture::Frame),
}

/// The newest frame and the clip it came from. Older ones are dropped, never queued.
type Slot = Arc<Mutex<Option<(PathBuf, Waiting)>>>;

pub struct Player {
    orders: mpsc::Sender<Order>,
    slot: Slot,
    /// Keeps the texture on screen alive until the next one replaces it.
    shown: Option<texture::Frame>,
}

impl Player {
    /// `new_frame` is called on a video thread whenever [`Player::take`] has something new.
    /// `shared` is the screen's graphics context, when it can be shared.
    pub fn new(shared: Option<Shared>, new_frame: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        let slot = Slot::default();
        let orders = Worker::start(shared, slot.clone(), Arc::new(new_frame))?;
        Ok(Self { orders, slot, shown: None })
    }

    pub fn play(&self, playlist: Playlist) {
        self.order(Order::Play(playlist));
    }

    pub fn stop(&self) {
        self.order(Order::Stop);
    }

    fn order(&self, order: Order) {
        // The worker only goes away with the player, so there is no one left to tell.
        let _ = self.orders.send(order);
    }

    /// The newest frame, if there is one that has not been taken. Call it while the screen's graphics context
    /// is current, which is the case just before drawing.
    pub fn take(&mut self) -> Option<(PathBuf, slint::Image)> {
        let (clip, waiting) = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        let image = match waiting {
            Waiting::Pixels(pixels) => slint::Image::from_rgba8_premultiplied(pixels),
            Waiting::Texture(frame) => {
                let image = frame.image()?;
                self.shown = Some(frame);
                image
            }
        };
        Some((clip, image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_clip_goes_on_after_its_end() {
        // Needs one of the real clips, which are not kept with the code.
        let path = std::env::var_os("BOOTY_MEDIA").map(|media| PathBuf::from(media).join("screenscraper/37436.mp4"));
        let Some(path) = path.filter(|path| path.exists()) else { return };
        prepare().unwrap();
        let frames = Arc::new(AtomicU32::new(0));
        let count = frames.clone();
        let new_frame = move || {
            count.fetch_add(1, Ordering::Relaxed);
        };
        let player = Player::new(None, new_frame).unwrap();
        // One second of it, 30 pictures, well inside the file.
        let clip = Clip { path, start: Duration::from_millis(10010), end: Duration::from_millis(11010) };
        player.play(Playlist { clips: vec![clip], width: 80, height: 60 });
        let start = std::time::Instant::now();
        while frames.load(Ordering::Relaxed) < 100 && start.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(frames.load(Ordering::Relaxed) >= 100, "it stopped after {} pictures", frames.load(Ordering::Relaxed));
    }
}
