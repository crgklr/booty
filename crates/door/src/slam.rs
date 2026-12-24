//! Two moves that carry one screen into the next: PLAY slamming across to become the loading meter, and a cover
//! growing into its game.

use crate::{
    motion::{Clock, Feel, Spring},
    screen,
};
use std::time::Duration;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    fn toward(self, to: Self, by: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * by;
        Self::new(mix(self.x, to.x), mix(self.y, to.y), mix(self.width, to.width), mix(self.height, to.height))
    }
}

/// The meter: a column at the right edge that fills from the bottom.
fn column() -> Rect {
    Rect::new(screen::wide(), 0.0, 1280.0 - screen::wide(), screen::tall() - CANCEL)
}
/// Height of the button below it.
const CANCEL: f32 = 120.0;
/// PLAY crosses the screen, then drops into the meter.
const ACROSS: f32 = 0.13;
const DROP: f32 = 0.26;

#[derive(Debug)]
pub struct Meter {
    /// Where PLAY was, and the seconds since it was hit.
    slam: Option<(Rect, f32)>,
    /// 0 to 100, chasing the real number so it never jumps.
    level: Spring,
    clock: Clock,
}

impl Meter {
    /// Already in place, for a door that opens on a send under way.
    pub fn at(percent: f32) -> Self {
        Self { slam: None, level: Spring::resting(percent), clock: Clock::default() }
    }

    pub fn from_play(play: Rect) -> Self {
        Self { slam: Some((play, 0.0)), ..Self::at(0.0) }
    }

    pub fn fill_to(&mut self, percent: u8) {
        self.level.target = f32::from(percent);
    }

    pub fn settled(&self) -> bool {
        self.slam.is_none()
    }

    pub fn moving(&self) -> bool {
        self.slam.is_some() || self.level.at != self.level.target
    }

    pub fn frame(&mut self, time: Duration) {
        for dt in self.clock.steps(time) {
            self.level.step(dt, Feel { speed: 9.0, damping: 1.0 });
        }
        self.level.settle(0.05);
        if let Some((_, since)) = &mut self.slam {
            *since += time.as_secs_f32();
        }
        self.slam = self.slam.filter(|(_, since)| *since < ACROSS + DROP);
    }

    pub fn fill(&self) -> Rect {
        let whole = column();
        let height = whole.height * (self.level.at / 100.0).clamp(0.0, 1.0);
        let column = Rect { y: whole.height - height, height, ..whole };
        let Some((play, since)) = self.slam else { return column };
        let across = Rect::new(0.0, play.y, 1280.0, play.height);
        if since < ACROSS {
            // Fast from the first frame, like something thrown.
            play.toward(across, 1.0 - (1.0 - since / ACROSS).powi(2))
        } else {
            let part = ((since - ACROSS) / DROP).min(1.0);
            across.toward(column, part * part * (3.0 - 2.0 * part))
        }
    }
}

/// Where the open book's gameplay is once the shelf has settled.
pub const OPEN_BOOK: Rect = Rect::new(192.0, 0.0, 800.0, 600.0);
const GROW: f32 = 0.26;

/// A cover, a row's picture or a small clip, on its way to being the open book.
#[derive(Debug, Clone, Copy)]
pub struct Grow {
    from: Rect,
    since: f32,
}

impl Grow {
    pub fn from(from: Rect) -> Self {
        Self { from, since: 0.0 }
    }

    pub fn frame(&mut self, time: Duration) {
        self.since += time.as_secs_f32();
    }

    pub fn there(&self) -> bool {
        self.since >= GROW
    }

    pub fn rect(&self) -> Rect {
        self.from.toward(OPEN_BOOK, 1.0 - (1.0 - (self.since / GROW).min(1.0)).powi(3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);
    const PLAY: Rect = Rect::new(792.0, 600.0, 200.0, 200.0);

    #[test]
    fn play_crosses_the_screen_and_ends_as_the_meter() {
        let mut meter = Meter::from_play(PLAY);
        assert_eq!(meter.fill(), PLAY);
        let mut widest: f32 = 0.0;
        while !meter.settled() {
            meter.frame(FRAME);
            widest = widest.max(meter.fill().width);
        }
        assert!(widest > 1200.0);
        assert_eq!(meter.fill(), Rect::new(1067.0, 680.0, 213.0, 0.0));
    }

    #[test]
    fn progress_during_the_slam_is_not_lost() {
        let mut meter = Meter::from_play(PLAY);
        meter.fill_to(50);
        (0..150).for_each(|_| meter.frame(FRAME));
        assert_eq!(meter.fill(), Rect::new(1067.0, 340.0, 213.0, 340.0));
        assert!(!meter.moving());
    }

    #[test]
    fn a_cover_grows_into_the_open_book() {
        let mut grow = Grow::from(Rect::new(400.0, 267.0, 200.0, 266.0));
        assert_eq!(grow.rect().x, 400.0);
        (0..20).for_each(|_| grow.frame(FRAME));
        assert!(grow.there());
        assert_eq!(grow.rect(), OPEN_BOOK);
    }
}
