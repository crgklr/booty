//! The splash, exactly as Craig approved it: game art flips inside the big B, THE FIRST BITE slams in and the B
//! jolts, the loader line follows, and it holds.

use std::time::Duration;

/// How long each picture stays.
const FLIP: u32 = 130;
/// 36 pictures' worth. If the games are not ready by then, the art simply keeps flipping.
pub const END: Duration = Duration::from_millis(FLIP as u64 * 36);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// Counts up forever; the caller wraps it onto the pictures it has.
    pub flip: usize,
    pub b_scale: f32,
    pub bite_scale: f32,
    pub bite_opacity: f32,
    pub line_opacity: f32,
}

type Keys = &'static [(f32, f32)];
const B_SCALE: Keys = &[(0.0, 1.0), (760.0, 1.0), (830.0, 0.945), (950.0, 1.02), (1050.0, 1.0)];
const BITE_OPACITY: Keys = &[(0.0, 0.0), (580.0, 0.0), (690.0, 1.0)];
const BITE_SCALE: Keys = &[(0.0, 0.2), (580.0, 0.2), (780.0, 1.3), (890.0, 0.94), (990.0, 1.03), (1070.0, 1.0)];
const LINE_OPACITY: Keys = &[(0.0, 0.0), (1400.0, 0.0), (1700.0, 1.0)];

pub fn at(time: Duration) -> Moment {
    let ms = time.as_secs_f32() * 1000.0;
    Moment {
        flip: (time.as_millis() / u128::from(FLIP)) as usize,
        b_scale: along(B_SCALE, ms),
        bite_scale: along(BITE_SCALE, ms),
        bite_opacity: along(BITE_OPACITY, ms),
        line_opacity: along(LINE_OPACITY, ms),
    }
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
    fn it_keeps_the_approved_timing() {
        let first = at(MS(0));
        assert_eq!((first.flip, first.b_scale, first.bite_opacity, first.line_opacity), (0, 1.0, 0.0, 0.0));
        assert_eq!(at(MS(129)).flip, 0);
        assert_eq!(at(MS(130)).flip, 1);
        assert!((at(MS(780)).bite_scale - 1.3).abs() < 0.001);
        assert!((at(MS(830)).b_scale - 0.945).abs() < 0.001);
        assert_eq!(at(MS(1400)).line_opacity, 0.0);
        let held = at(END);
        assert_eq!((held.b_scale, held.bite_scale, held.bite_opacity, held.line_opacity), (1.0, 1.0, 1.0, 1.0));
        assert!(END - MS(1700) >= MS(2900), "it holds for about three seconds");
    }

    #[test]
    fn slow_loading_keeps_the_art_flipping_and_the_words_still() {
        let late = at(MS(60_000));
        assert!(late.flip > at(MS(59_000)).flip);
        assert_eq!((late.b_scale, late.bite_scale), (1.0, 1.0));
    }
}
