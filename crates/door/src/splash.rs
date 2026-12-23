//! The splash: game art flips inside the big B, the line under it comes in, and it holds.

use std::time::Duration;

/// How long each picture stays.
const FLIP: u32 = 130;
/// 36 pictures' worth. If the games are not ready by then, the art simply keeps flipping.
pub const END: Duration = Duration::from_millis(FLIP as u64 * 36);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// Counts up forever; the caller wraps it onto the pictures it has.
    pub flip: usize,
    pub line_opacity: f32,
}

type Keys = &'static [(f32, f32)];
const LINE_OPACITY: Keys = &[(0.0, 0.0), (580.0, 0.0), (880.0, 1.0)];

pub fn at(time: Duration) -> Moment {
    let ms = time.as_secs_f32() * 1000.0;
    Moment { flip: (time.as_millis() / u128::from(FLIP)) as usize, line_opacity: along(LINE_OPACITY, ms) }
}

fn along(keys: Keys, ms: f32) -> f32 {
    for pair in keys.windows(2) {
        let ((t0, v0), (t1, v1)) = (pair[0], pair[1]);
        if ms <= t1 {
            return v0 + (v1 - v0) * ((ms - t0) / (t1 - t0)).clamp(0.0, 1.0);
        }
    }
    keys.last().map_or(0.0, |k| k.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn it_keeps_its_timing() {
        let first = at(MS(0));
        assert_eq!((first.flip, first.line_opacity), (0, 0.0));
        assert_eq!(at(MS(129)).flip, 0);
        assert_eq!(at(MS(130)).flip, 1);
        assert_eq!(at(MS(580)).line_opacity, 0.0);
        assert_eq!(at(END).line_opacity, 1.0);
        assert!(END - MS(880) >= MS(2900), "it holds for about three seconds");
    }

    #[test]
    fn slow_loading_keeps_the_art_flipping_and_the_words_still() {
        let late = at(MS(60_000));
        assert!(late.flip > at(MS(59_000)).flip);
        assert_eq!(late.line_opacity, 1.0);
    }
}
