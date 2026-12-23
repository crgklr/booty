//! The outline of the drop zone, and how it changes its size without a tremble.
//!
//! The dashes fit each side exactly, so that every corner is closed. Fitting them anew to every width on the way would
//! make them jump about. So they are fitted to the size the zone is going to have, and the change is spread over the way.

use booty_ui::motion::{Feel, Spring};

/// The zone's own look is reached at the wide end, that of the narrow one at the other.
const RAMP: std::ops::Range<f32> = 340.0..420.0;
/// A dash and the gap after it, and the gap alone, in strokes.
const EACH: f32 = 6.4;
const GAP: f32 = 2.2;
/// The window's size has not changed for this long, in seconds: the person's hand has let go of it.
const CALM: f32 = 0.15;

/// Everything about the outline that depends on how wide the zone is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// From the sides and the bottom, and from the top, which is clear of the window's buttons.
    pub inset: f32,
    pub head: f32,
    pub thick: f32,
    /// Between the outline and the words.
    pub pad: f32,
}

impl Look {
    fn at(width: f32, clear: f32) -> Self {
        let far = ((width - RAMP.start) / (RAMP.end - RAMP.start)).clamp(0.0, 1.0);
        let between = |narrow: f32, wide: f32| narrow + (wide - narrow) * far;
        Self {
            inset: between(10.0, 28.0),
            head: between(clear.max(10.0), 28.0),
            thick: between(6.0, 9.0),
            pad: between(20.0, 72.0),
        }
    }
}

/// From one dash to the next, so that a whole number of them fills this side.
fn fit(long: f32, thick: f32) -> f32 {
    let all = long + thick * GAP;
    all / (all / (thick * EACH)).round().max(2.0)
}

pub struct Outline {
    /// From one dash to the next, along the top and down the sides.
    across: Spring,
    down: Spring,
    /// Counts down while the window is being resized. The dashes keep their number of strokes until then.
    calm: Option<f32>,
    size: [f32; 2],
    pub clear: f32,
}

impl Default for Outline {
    fn default() -> Self {
        Self { across: Spring::resting(0.0), down: Spring::resting(0.0), calm: None, size: [0.0; 2], clear: 0.0 }
    }
}

impl Outline {
    /// The size the zone is on its way to.
    pub fn aim(&mut self, width: f32, height: f32) {
        let before = std::mem::replace(&mut self.size, [width, height]);
        if self.calm.is_none() {
            return self.fit();
        }
        let thicker = Look::at(width, self.clear).thick / Look::at(before[0], self.clear).thick;
        for side in [&mut self.across, &mut self.down] {
            *side = Spring::resting(side.at * thicker);
        }
    }

    fn fit(&mut self) {
        let look = Look::at(self.size[0], self.clear);
        self.across.target = fit(self.size[0] - 2.0 * look.inset, look.thick);
        self.down.target = fit(self.size[1] - look.head - look.inset, look.thick);
    }

    /// The person's hand is on the window's edge.
    pub fn hold(&mut self) {
        self.calm = Some(CALM);
    }

    pub fn rest(&mut self) {
        self.calm = None;
        self.fit();
        for side in [&mut self.across, &mut self.down] {
            *side = Spring::resting(side.target);
        }
    }

    pub fn tick(&mut self, dt: f32, feel: Feel) {
        if let Some(left) = &mut self.calm {
            *left -= dt;
            if *left <= 0.0 {
                self.calm = None;
                self.fit();
            }
        }
        self.across.step(dt, feel);
        self.down.step(dt, feel);
    }

    pub fn settle(&mut self) -> bool {
        self.calm.is_none() & self.across.settle(0.02) & self.down.settle(0.02)
    }

    /// The look of a zone that rests at this width.
    pub fn resting(&self, width: f32) -> Look {
        Look::at(width, self.clear)
    }

    /// The look at this width, and from one dash to the next along the top and down the sides.
    pub fn at(&self, width: f32) -> (Look, f32, f32) {
        (Look::at(width, self.clear), self.across.at, self.down.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_rest_a_whole_number_of_dashes_fills_each_side() {
        for width in (136..1400).step_by(7) {
            let mut outline = Outline { clear: 34.0, ..Outline::default() };
            outline.aim(width as f32, 600.0);
            outline.rest();
            let (look, across, down) = outline.at(width as f32);
            let whole = |long: f32, each: f32| {
                let many = (long + look.thick * GAP) / each;
                assert!((many - many.round()).abs() < 0.01 && many > 1.9, "{many} at {width}");
            };
            whole(width as f32 - 2.0 * look.inset, across);
            whole(600.0 - look.head - look.inset, down);
        }
    }

    #[test]
    fn while_the_window_is_resized_the_dashes_keep_their_length() {
        let mut outline = Outline::default();
        outline.aim(800.0, 600.0);
        outline.rest();
        let before = outline.at(800.0).1;
        for width in 800..900 {
            outline.hold();
            outline.aim(width as f32, 600.0);
            outline.tick(1.0 / 60.0, Feel { speed: 17.0, damping: 0.78 });
            assert_eq!(outline.at(width as f32).1, before);
        }
        assert!(!outline.settle());
        for _ in 0..500 {
            outline.tick(1.0 / 240.0, Feel { speed: 17.0, damping: 0.78 });
        }
        assert!(outline.settle());
        assert_ne!(outline.at(899.0).1, before);
    }
}
