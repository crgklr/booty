//! How bright the screen is: what the owner chose, less when nobody is there, none in the end.

use std::{process::Command, sync::mpsc, thread, time::Duration};

/// What the screen does when nobody touches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rest {
    Awake,
    /// Gameplay, one game after another.
    Gameplay,
    Dim,
    Off,
}

/// How long nobody has to be there. `None` is never.
#[derive(Debug, Clone, Copy)]
pub struct Times {
    pub gameplay: Option<Duration>,
    pub dim: Option<Duration>,
    pub off: Option<Duration>,
}

/// `busy` is true while a game is on the cabinet or on its way: then no gameplay runs beside the real one.
pub fn rest(quiet: Duration, times: Times, busy: bool) -> Rest {
    let past = |time: Option<Duration>| time.is_some_and(|time| quiet >= time);
    if past(times.off) {
        Rest::Off
    } else if past(times.dim) {
        Rest::Dim
    } else if past(times.gameplay) && !busy {
        Rest::Gameplay
    } else {
        Rest::Awake
    }
}

/// Levels on the settings page.
pub const LEVELS: u8 = 8;

/// The screen's own light, in percent.
pub fn percent(level: u8, rest: Rest) -> u8 {
    match rest {
        Rest::Awake | Rest::Gameplay => (u16::from(level.clamp(1, LEVELS)) * 100 / u16::from(LEVELS)) as u8,
        Rest::Dim => 5,
        Rest::Off => 0,
    }
}

/// How dark a black layer over the picture makes up for a screen whose own light cannot be set.
pub fn shade(level: u8, rest: Rest, own_light: bool) -> f32 {
    match rest {
        Rest::Off => 1.0,
        _ if own_light => 0.0,
        Rest::Dim => 0.8,
        Rest::Awake | Rest::Gameplay => f32::from(LEVELS - level.clamp(1, LEVELS)) * 0.09,
    }
}

/// Sets the screen's own light over its video cable, which takes most of a second each time.
pub struct Light {
    wanted: mpsc::Sender<u8>,
}

impl Light {
    /// `works` hears whether this screen's light can be set, after each try.
    pub fn new(works: impl Fn(bool) + Send + 'static) -> std::io::Result<Self> {
        let (wanted, inbox) = mpsc::channel::<u8>();
        thread::Builder::new().name("light".into()).spawn(move || {
            while let Ok(mut percent) = inbox.recv() {
                // Only the newest wish counts.
                while let Ok(newer) = inbox.try_recv() {
                    percent = newer;
                }
                let set = Command::new("ddcutil").args(["setvcp", "10", &percent.to_string()]).output();
                works(match set {
                    Ok(done) if done.status.success() => true,
                    Ok(done) => {
                        log::warn!("the screen's light: {}", String::from_utf8_lossy(&done.stderr).trim());
                        false
                    }
                    Err(e) => {
                        log::warn!("the screen's light cannot be set: {e}");
                        false
                    }
                });
            }
        })?;
        Ok(Self { wanted })
    }

    pub fn set(&self, percent: u8) {
        // Its thread lives as long as the door.
        let _ = self.wanted.send(percent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn minutes(n: u64) -> Option<Duration> {
        Some(Duration::from_secs(n * 60))
    }

    #[test]
    fn it_rests_in_steps_and_never_when_told_never() {
        let times = Times { gameplay: Some(Duration::from_secs(90)), dim: minutes(10), off: minutes(45) };
        let at = |n: u64, busy| rest(Duration::from_secs(n), times, busy);
        assert_eq!([at(89, false), at(90, false), at(600, false), at(2700, false)], [
            Rest::Awake,
            Rest::Gameplay,
            Rest::Dim,
            Rest::Off
        ]);
        assert_eq!([at(90, true), at(600, true)], [Rest::Awake, Rest::Dim]);
        let never = Times { gameplay: None, dim: None, off: None };
        assert_eq!(rest(Duration::from_secs(1 << 30), never, false), Rest::Awake);
    }

    #[test]
    fn off_is_black_on_any_screen_and_awake_is_never_black() {
        for own in [true, false] {
            assert_eq!(shade(8, Rest::Off, own), 1.0);
            assert_eq!(shade(8, Rest::Awake, own), 0.0);
            assert!((0..=9).all(|level| shade(level, Rest::Awake, own) < 0.7 && percent(level, Rest::Awake) > 10));
        }
    }
}
