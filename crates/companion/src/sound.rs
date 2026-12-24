//! The menu sounds. Craig chose most of them, and `tools/make_sounds.py` makes the others.
//!
//! A thread of its own holds the way to the speakers, because opening one takes a moment. It is let go of when nothing
//! has been heard for a while, so that an app nobody touches costs nothing, and the next sound finds the speakers that
//! are in use by then. A computer without any is no problem: then there is no sound.

use cpal::{
    BufferSize, FromSample, SampleFormat, SizedSample, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    /// The cursor is on another game, SD card or key.
    Move,
    Choose,
    Back,
    /// The cursor is on a key in Settings, and then that is pressed.
    SettingsHover,
    SettingsClick,
    /// The SD card looks out of the eject key, and then it comes out.
    EjectHover,
    EjectClick,
    /// Files were let go over the window.
    FilesDropped,
    /// A copied game is in its place.
    GameAdded,
    /// All the games that were dropped are there, with their art.
    AllAdded,
    /// A new SD card is made.
    SetupDone,
    Ready,
    Trouble,
}

const ALL: [Sound; 13] = [
    Sound::Move,
    Sound::Choose,
    Sound::Back,
    Sound::SettingsHover,
    Sound::SettingsClick,
    Sound::EjectHover,
    Sound::EjectClick,
    Sound::FilesDropped,
    Sound::GameAdded,
    Sound::AllAdded,
    Sound::SetupDone,
    Sound::Ready,
    Sound::Trouble,
];
/// Of the files.
const RATE: f32 = 44100.0;
const QUIET: Duration = Duration::from_secs(20);
/// After a choice another screen comes in under the mouse. That is not the person moving the cursor.
const AFTER: Duration = Duration::from_millis(250);
/// About 10 ms, so that a sound comes with the picture.
const SHORT: u32 = 512;
/// A sound that is cut off fades this much with every step, instead of clicking.
const FADE: f32 = 0.985;

fn file(sound: Sound) -> &'static [u8] {
    match sound {
        Sound::Move => include_bytes!("../sounds/move-to-game-or-button.wav"),
        Sound::Choose => include_bytes!("../sounds/button-click.wav"),
        Sound::Back => include_bytes!("../sounds/back-click.wav"),
        Sound::SettingsHover => include_bytes!("../sounds/settings-button-hover.wav"),
        Sound::SettingsClick => include_bytes!("../sounds/settings-button-click.wav"),
        Sound::EjectHover => include_bytes!("../sounds/eject-hover.wav"),
        Sound::EjectClick => include_bytes!("../sounds/eject-click.wav"),
        Sound::FilesDropped => include_bytes!("../sounds/files-dropped.wav"),
        Sound::GameAdded => include_bytes!("../sounds/game-added.wav"),
        Sound::AllAdded => include_bytes!("../sounds/all-games-added.wav"),
        Sound::SetupDone => include_bytes!("../sounds/setup-done.wav"),
        Sound::Ready => include_bytes!("../sounds/sd-card-ready.wav"),
        Sound::Trouble => include_bytes!("../sounds/problem.wav"),
    }
}

/// The files are all written the same way: 44 bytes about them, then the sound.
fn samples(sound: Sound) -> Arc<[f32]> {
    file(sound)[44..].as_chunks().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0).collect()
}

pub struct Sounds {
    say: Sender<Sound>,
    /// There while the sounds are off.
    note: PathBuf,
    on: bool,
    chosen: Option<Instant>,
    /// What is played to its end plays until then, unless something is chosen.
    music: Option<Instant>,
}

impl Sound {
    /// How long the mouse may not cut it off: up to where it has faded.
    fn lasts(self) -> Option<Duration> {
        match self {
            Self::SetupDone => Some(Duration::from_millis(4500)),
            Self::AllAdded => Some(Duration::from_millis(1500)),
            _ => None,
        }
    }
}

impl Sounds {
    pub fn new(note: PathBuf) -> Self {
        let (say, hear) = channel();
        if let Err(why) = std::thread::Builder::new().name("sounds".into()).spawn(move || speak(&hear)) {
            log::warn!("no sounds: {why}");
        }
        Self { say, on: !note.exists(), note, chosen: None, music: None }
    }

    pub fn play(&mut self, sound: Sound) {
        if !matches!(sound, Sound::Move | Sound::SettingsHover | Sound::EjectHover) {
            self.chosen = Some(Instant::now());
            self.music = sound.lasts().map(|time| Instant::now() + time);
        } else if self.chosen.is_some_and(|then| then.elapsed() < AFTER)
            || self.music.is_some_and(|end| Instant::now() < end)
        {
            return;
        }
        if self.on {
            log::debug!("sound: {sound:?}");
            let _ = self.say.send(sound);
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    pub fn switch(&mut self) {
        self.on = !self.on;
        let kept = if self.on {
            fs::remove_file(&self.note)
        } else {
            self.note.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&self.note, ""))
        };
        if let Err(why) = kept {
            log::warn!("whether sounds are on is not kept: {why}");
        }
    }
}

struct Speakers {
    /// They play until this is dropped.
    _stream: cpal::Stream,
    give: Sender<Voice>,
    /// Unplugged, or the system uses others now.
    gone: Arc<AtomicBool>,
}

fn speak(hear: &Receiver<Sound>) {
    let files = ALL.map(samples);
    let mut open: Option<Speakers> = None;
    loop {
        let sound = match hear.recv_timeout(QUIET) {
            Ok(sound) => sound,
            Err(RecvTimeoutError::Timeout) => {
                open = None;
                // Nothing to wait for but the next one.
                match hear.recv() {
                    Ok(sound) => sound,
                    Err(_) => return,
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if open.as_ref().is_some_and(|speakers| speakers.gone.load(Ordering::Relaxed)) {
            open = None;
        }
        if open.is_none() {
            match speakers() {
                Ok(new) => open = Some(new),
                Err(why) => log::info!("no speakers: {why}"),
            }
        }
        // What was asked for while they opened is late by now, except the last.
        let sound = hear.try_iter().last().unwrap_or(sound);
        if let Some(speakers) = &open {
            let _ = speakers.give.send(Voice {
                sound,
                wave: files[sound as usize].clone(),
                at: 0.0,
                loud: 1.0,
                cut: false,
            });
        }
    }
}

fn speakers() -> Result<Speakers, Box<dyn std::error::Error>> {
    let device = cpal::default_host().default_output_device().ok_or("there are none")?;
    let config = device.default_output_config()?;
    let mut wanted: cpal::StreamConfig = config.into();
    if let SupportedBufferSize::Range { min, max } = config.buffer_size() {
        wanted.buffer_size = BufferSize::Fixed(SHORT.clamp(*min, *max));
    }
    let open = |wanted: cpal::StreamConfig| match config.sample_format() {
        SampleFormat::F32 => stream::<f32>(&device, wanted),
        SampleFormat::I32 => stream::<i32>(&device, wanted),
        SampleFormat::I16 => stream::<i16>(&device, wanted),
        SampleFormat::U16 => stream::<u16>(&device, wanted),
        SampleFormat::U8 => stream::<u8>(&device, wanted),
        other => Err(format!("they want {other}").into()),
    };
    open(wanted).or_else(|_| open(config.into()))
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
) -> Result<Speakers, Box<dyn std::error::Error>> {
    let (give, take) = channel();
    let gone = Arc::new(AtomicBool::new(false));
    let lost = gone.clone();
    let (channels, step) = (usize::from(config.channels).max(1), RATE / config.sample_rate as f32);
    let mut voices: Vec<Voice> = Vec::with_capacity(16);
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            for voice in take.try_iter() {
                join(&mut voices, voice);
            }
            for frame in out.chunks_mut(channels) {
                frame.fill(T::from_sample(next(&mut voices, step)));
            }
        },
        move |why: cpal::Error| {
            // A late moment is over when it is told. Anything else, and the speakers are opened anew for the next sound.
            if !matches!(why.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied) {
                log::info!("the speakers are gone: {why}");
                lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )?;
    stream.play()?;
    Ok(Speakers { _stream: stream, give, gone })
}

struct Voice {
    sound: Sound,
    wave: Arc<[f32]>,
    at: f32,
    loud: f32,
    cut: bool,
}

/// The same sound again takes the place of the one before it, as on an arcade board: a fast sweep is a row of clean
/// ticks and never a pile of them.
fn join(voices: &mut Vec<Voice>, voice: Voice) {
    voices.iter_mut().filter(|other| other.sound == voice.sound).for_each(|other| other.cut = true);
    voices.push(voice);
}

fn next(voices: &mut Vec<Voice>, step: f32) -> f32 {
    let mut all = 0.0;
    voices.retain_mut(|voice| {
        let (n, part) = (voice.at as usize, voice.at.fract());
        let Some(&here) = voice.wave.get(n) else { return false };
        let after = voice.wave.get(n + 1).copied().unwrap_or(0.0);
        all += (here + (after - here) * part) * voice.loud;
        voice.at += step;
        if voice.cut {
            voice.loud *= FADE;
        }
        voice.loud > 0.001
    });
    all.clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_a_file_that_can_be_played_and_ends_in_silence() {
        for (n, sound) in ALL.into_iter().enumerate() {
            assert_eq!(sound as usize, n);
            let (head, wave) = (file(sound), samples(sound));
            assert_eq!((&head[..4], &head[36..40]), (&b"RIFF"[..], &b"data"[..]), "{sound:?}");
            assert_eq!(head[22..28], [1, 0, 0x44, 0xac, 0, 0], "{sound:?} is one channel at 44100");
            let peak = wave.iter().fold(0.0, |most: f32, at| most.max(at.abs()));
            assert!((0.2..0.7).contains(&peak), "{sound:?} {peak}");
            assert!(wave.last().unwrap().abs() < 0.01, "{sound:?} would end in a click");
        }
        assert!(samples(Sound::Move).len() < 44100 / 2, "the cursor is quick");
    }

    #[test]
    fn a_fast_sweep_is_never_a_pile_of_sounds() {
        let wave = samples(Sound::Move);
        let mut voices = Vec::new();
        let mut most = 0.0_f32;
        for n in 0..48000 {
            if n % 960 == 0 {
                join(&mut voices, Voice { sound: Sound::Move, wave: wave.clone(), at: 0.0, loud: 1.0, cut: false });
            }
            most = most.max(next(&mut voices, RATE / 48000.0).abs());
            assert!(voices.len() <= 2);
        }
        assert!(most < 0.6, "{most}");
        for _ in 0..48000 {
            next(&mut voices, RATE / 48000.0);
        }
        assert!(voices.is_empty());
    }

    #[test]
    fn off_is_kept_and_a_screen_under_the_mouse_is_silent() {
        let note = std::env::temp_dir().join(format!("booty-sounds-{}/off", std::process::id()));
        let mut sounds = Sounds::new(note.clone());
        assert!(sounds.on());
        sounds.switch();
        assert!(!Sounds::new(note.clone()).on());
        sounds.switch();
        assert!(Sounds::new(note.clone()).on());
        let (say, heard) = channel();
        sounds.say = say;
        sounds.play(Sound::Move);
        sounds.play(Sound::Choose);
        sounds.play(Sound::Move);
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), [Sound::Move, Sound::Choose]);
        fs::remove_dir_all(note.parent().unwrap()).unwrap();
    }
}
