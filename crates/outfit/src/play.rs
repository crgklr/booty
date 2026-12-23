//! Plays the picture part of a clip, over and over and at its own speed, with nothing but what is in the program.
//!
//! One thread reads the file into memory as fast as the SD card lets it and closes it. Another decodes and shows. A
//! clip is never slowed down by what else is written to the SD card, except for a moment at its very start.

use crate::{
    mp4::{Movie, Mp4Error},
    still::{colors, is_beginning, key_at, stream},
};
use openh264::{
    OpenH264API,
    decoder::{DecodedYUV, Decoder, DecoderConfig, Flush},
    formats::YUVSource,
};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, VecDeque},
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Decoded and waiting for their moment. Each is some megabytes.
const AHEAD: usize = 4;
/// Clip times are kept in whole milliseconds.
const ROUNDING: Duration = Duration::from_millis(1);

#[derive(Debug, thiserror::Error)]
pub(crate) enum PlayError {
    #[error(transparent)]
    Mp4(#[from] Mp4Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("a picture could not be decoded: {0}")]
    Decode(#[from] openh264::Error),
    #[error("there is no picture there")]
    Nothing,
}

/// One picture of a clip, four bytes to a pixel: red, green, blue and 255.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A clip that plays until this is dropped or stopped.
pub struct Playing {
    tape: Arc<Tape>,
    reader: Option<JoinHandle<()>>,
}

impl Playing {
    /// From the picture at `start` to the one at `end`, then again. `show` is called on a thread of its own, at the moment
    /// each picture is due.
    pub fn start(path: PathBuf, start: Duration, end: Duration, show: impl FnMut(Frame) + Send + 'static) -> Self {
        let tape = Arc::new(Tape::default());
        let (read, play) = (tape.clone(), tape.clone());
        let name = path.clone();
        let reader = thread::spawn(move || {
            if let Err(error) = read.fill(&path, start, end) {
                log::warn!("{} cannot be read: {error}", path.display());
            }
            read.change(|state| state.whole = true);
        });
        thread::spawn(move || {
            if let Err(error) = play.run(start, end, show) {
                log::warn!("{} cannot be played: {error}", name.display());
            }
        });
        Self { tape, reader: Some(reader) }
    }

    /// Stops at once. When what it gives has been waited for, the file is closed.
    pub fn stop(mut self) -> Option<JoinHandle<()>> {
        self.reader.take()
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.tape.change(|state| state.stopped = true);
    }
}

/// The part of the file that is played, as it comes in.
#[derive(Default)]
struct Tape {
    state: Mutex<State>,
    news: Condvar,
}

#[derive(Default)]
struct State {
    /// From the clip. Empty until its index has been read.
    setup: Vec<u8>,
    hd_color: bool,
    /// In decoding order: when each is shown, and its data ready for the decoder.
    pictures: Vec<(Duration, Arc<[u8]>)>,
    /// No more will come.
    whole: bool,
    stopped: bool,
}

enum Next {
    Picture(Duration, Arc<[u8]>),
    /// All of them have been given.
    End,
    Stopped,
}

impl Tape {
    fn held(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, what: impl FnOnce(&mut State)) {
        what(&mut self.held());
        self.news.notify_all();
    }

    fn fill(&self, path: &Path, start: Duration, end: Duration) -> Result<(), PlayError> {
        let mut file = File::open(path)?;
        let movie = Movie::read(&mut file)?;
        let key = key_at(&movie, start).ok_or(PlayError::Nothing)?;
        let first = movie.keys[key];
        let from = movie.pictures[first].at;
        let last = movie.pictures.iter().rposition(|p| p.at <= end + ROUNDING).ok_or(PlayError::Nothing)?;
        self.change(|state| (state.setup, state.hd_color) = (movie.setup.clone(), movie.says_hd_color));
        let mut data = |n: usize| movie.picture(&mut file, &movie.pictures[n]);
        let keep = |n: usize, data: &[u8]| {
            let ready = stream(&movie.setup, data).ok_or(PlayError::Nothing)?;
            self.change(|state| state.pictures.push((movie.pictures[n].at, ready.into())));
            Ok::<_, PlayError>(())
        };
        let picture = data(first)?;
        // Not every key is a place where a decoder can begin. The key before gets it going.
        if key > 0 && !is_beginning(&movie.setup, &picture) {
            let before = movie.keys[key - 1];
            keep(before, &data(before)?)?;
        }
        keep(first, &picture)?;
        // Those shown before the key lean on pictures that are left out here.
        for n in (first + 1..=last).filter(|&n| movie.pictures[n].at >= from) {
            if self.held().stopped {
                break;
            }
            keep(n, &data(n)?)?;
        }
        Ok(())
    }

    /// The picture `n`, waiting for it if it is still on its way.
    fn next(&self, n: usize) -> Next {
        let mut state = self.held();
        loop {
            if state.stopped {
                return Next::Stopped;
            }
            if let Some((at, data)) = state.pictures.get(n) {
                return Next::Picture(*at, data.clone());
            }
            if state.whole {
                return Next::End;
            }
            state = self.news.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// `false` if it was stopped before that.
    fn sleep_until(&self, moment: Instant) -> bool {
        let mut state = self.held();
        loop {
            let left = moment.saturating_duration_since(Instant::now());
            if state.stopped || left.is_zero() {
                return !state.stopped;
            }
            state = self.news.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn run(&self, start: Duration, end: Duration, mut show: impl FnMut(Frame)) -> Result<(), PlayError> {
        let mut reel = Reel::new(self, start, end)?;
        let mut ready: VecDeque<(Duration, Frame)> = VecDeque::new();
        // When the first picture was shown.
        let mut began: Option<Instant> = None;
        loop {
            let late = began.zip(ready.front()).is_some_and(|(began, (at, _))| began + *at <= Instant::now());
            if ready.len() < AHEAD && !late {
                match reel.next()? {
                    Some(frame) => ready.push_back(frame),
                    None => return Ok(()),
                }
                continue;
            }
            let Some((at, frame)) = ready.pop_front() else { return Ok(()) };
            let now = Instant::now();
            let start = began.get_or_insert(now);
            let due = *start + at;
            // The start of a clip can outrun the SD card. Then it waits, rather than hurrying after.
            if let Some(late) = now.checked_duration_since(due).filter(|&late| late > Duration::from_millis(50)) {
                *start += late;
            }
            if !self.sleep_until(due) {
                return Ok(());
            }
            show(frame);
        }
    }
}

/// Gives the pictures in the order they are shown, round after round.
struct Reel<'a> {
    tape: &'a Tape,
    decoder: Decoder,
    start: Duration,
    end: Duration,
    /// Which comes next.
    n: usize,
    /// When those in the decoder are shown. It gives them out in this order.
    inside: BinaryHeap<Reverse<Duration>>,
    out: VecDeque<(Duration, Frame)>,
    /// Where this round starts on the clock of all rounds, and how far it has got.
    round: Duration,
    reached: Duration,
    /// From one picture to the next.
    step: Duration,
}

impl<'a> Reel<'a> {
    fn new(tape: &'a Tape, start: Duration, end: Duration) -> Result<Self, PlayError> {
        Ok(Self {
            tape,
            decoder: decoder()?,
            start,
            end,
            n: 0,
            inside: BinaryHeap::new(),
            out: VecDeque::new(),
            round: Duration::ZERO,
            reached: Duration::ZERO,
            step: Duration::from_millis(33),
        })
    }

    /// `None` once it was stopped.
    fn next(&mut self) -> Result<Option<(Duration, Frame)>, PlayError> {
        loop {
            if let Some(frame) = self.out.pop_front() {
                return Ok(Some(frame));
            }
            match self.tape.next(self.n) {
                Next::Stopped => return Ok(None),
                Next::Picture(at, data) => {
                    self.n += 1;
                    self.inside.push(Reverse(at));
                    let hd_color = self.tape.held().hd_color;
                    let shown = self.decoder.decode(&data)?.map(|picture| frame(&picture, hd_color));
                    if let Some(frame) = shown {
                        self.give(frame);
                    }
                }
                Next::End => {
                    let hd_color = self.tape.held().hd_color;
                    let left: Vec<Frame> =
                        self.decoder.flush_remaining()?.iter().map(|picture| frame(picture, hd_color)).collect();
                    left.into_iter().for_each(|frame| self.give(frame));
                    if self.reached == self.round && self.out.is_empty() {
                        return Err(PlayError::Nothing);
                    }
                    self.round = self.reached + self.step;
                    self.reached = self.round;
                    self.n = 0;
                    self.inside.clear();
                    self.decoder = decoder()?;
                }
            }
        }
    }

    fn give(&mut self, frame: Frame) {
        let Some(Reverse(at)) = self.inside.pop() else { return };
        if at + ROUNDING < self.start || at > self.end + ROUNDING {
            return;
        }
        let at = self.round + at.saturating_sub(self.start);
        self.step = Some(at.saturating_sub(self.reached)).filter(|step| !step.is_zero()).unwrap_or(self.step);
        self.reached = at;
        self.out.push_back((at, frame));
    }
}

fn decoder() -> Result<Decoder, openh264::Error> {
    // It holds pictures back until those shown before them are there.
    Decoder::with_api_config(OpenH264API::from_source(), DecoderConfig::new().flush_after_decode(Flush::NoFlush))
}

fn frame(picture: &DecodedYUV, hd_color: bool) -> Frame {
    let (width, height) = picture.dimensions();
    Frame { width: width as u32, height: height as u32, pixels: colors::<4>(picture, hd_color) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, sync::mpsc};

    /// The clips of the catalog that are here, with where each starts and ends.
    fn clips() -> Vec<(PathBuf, Duration, Duration)> {
        let place = |name| env::var_os(name).map(PathBuf::from).filter(|p| p.exists());
        let Some((catalog, media)) = place("BOOTY_CATALOG").zip(place("BOOTY_MEDIA")) else {
            println!("SKIPPED: BOOTY_CATALOG and BOOTY_MEDIA are not both set");
            return Vec::new();
        };
        let data = tempfile::tempdir().unwrap();
        let places = booty_library::Places {
            catalog,
            media: media.clone(),
            games: data.path().into(),
            data: data.path().into(),
        };
        let art = booty_library::Library::open(places).unwrap().art().unwrap();
        let mut clips: Vec<_> = art
            .values()
            .flatten()
            .filter_map(|art| Some((media.join(&art.path), art.clip.as_ref()?.start, art.clip.as_ref()?.end)))
            .collect();
        clips.sort();
        clips.dedup();
        clips
    }

    fn whole(path: &Path, start: Duration, end: Duration) -> Tape {
        let tape = Tape::default();
        tape.fill(path, start, end).unwrap();
        tape.change(|state| state.whole = true);
        tape
    }

    /// Two rounds of ten seconds: every picture once, in time order, and the loop starts with the first one again.
    #[test]
    fn a_clip_gives_every_picture_in_order_and_starts_again() {
        let every = if env::var_os("BOOTY_ALL_CLIPS").is_some() { 1 } else { 40 };
        for (path, start, end) in clips().into_iter().step_by(every) {
            let end = end.min(start + Duration::from_secs(10));
            let tape = whole(&path, start, end);
            let mut wanted: Vec<Duration> = tape.held().pictures.iter().map(|p| p.0).collect();
            wanted.retain(|&at| at + ROUNDING >= start && at <= end + ROUNDING);
            wanted.sort();
            let mut reel = Reel::new(&tape, start, end).unwrap();
            let round: Vec<(Duration, Frame)> = wanted.iter().map(|_| reel.next().unwrap().unwrap()).collect();
            let given: Vec<Duration> = round.iter().map(|(at, _)| *at).collect();
            let hoped: Vec<Duration> = wanted.iter().map(|&at| at.saturating_sub(start)).collect();
            assert_eq!(given, hoped, "{}", path.display());
            let (at, again) = reel.next().unwrap().unwrap();
            assert!(at > *given.last().unwrap());
            assert!(again.pixels == round[0].1.pixels, "{} starts with another picture", path.display());
            if let Some(out) = env::var_os("BOOTY_FRAMES").map(PathBuf::from) {
                for (n, (_, frame)) in round.iter().enumerate().step_by(50) {
                    let name = path.file_stem().unwrap().to_string_lossy();
                    let file =
                        out.join(format!("{name}-{}-{}x{}.rgba", wanted[n].as_micros(), frame.width, frame.height));
                    fs::write(file, &frame.pixels).unwrap();
                }
            }
        }
    }

    #[test]
    fn it_keeps_time_and_lets_go_of_the_file() {
        let Some((path, start, end)) = clips().into_iter().next() else { return };
        let (send, shown) = mpsc::channel();
        let playing = Playing::start(path, start, end, move |_| send.send(Instant::now()).unwrap_or_default());
        let times: Vec<Instant> = shown.iter().take(90).collect();
        playing.stop().unwrap().join().unwrap();
        let took = times[89] - times[0];
        // How much slower it is says something about the computer, and about a build without optimizing.
        assert!(took > Duration::from_millis(2900) && took < Duration::from_secs(9), "{took:?} for 89 pictures");
        assert!(shown.iter().count() < 3, "it stops at once");
    }

    #[test]
    fn a_file_that_is_no_clip_ends_quietly() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(&file, b"not a clip").unwrap();
        let (send, shown) = mpsc::channel::<()>();
        let playing = Playing::start(file.path().into(), Duration::ZERO, Duration::from_secs(1), move |_| {
            send.send(()).unwrap_or_default()
        });
        assert_eq!(shown.iter().count(), 0);
        playing.stop().unwrap().join().unwrap();
    }
}
