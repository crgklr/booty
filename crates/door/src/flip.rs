//! Things that turn over: a page's card, and rows and covers going over in a wave.

use std::time::Duration;

/// Half a turn, from facing front to edge on.
const HALF: f32 = 0.085;

/// Turns to its edge, changes what it shows, and turns back. A change of mind midway only changes what comes next.
#[derive(Debug, Clone, PartialEq)]
pub struct Flip<T> {
    shown: T,
    wanted: T,
    /// 1 facing front, 0 edge on.
    face: f32,
    /// Seconds until it starts.
    wait: f32,
}

impl<T: PartialEq + Clone> Flip<T> {
    pub fn showing(what: T) -> Self {
        Self { shown: what.clone(), wanted: what, face: 1.0, wait: 0.0 }
    }

    pub fn turn_to(&mut self, what: T, wait: f32) {
        if self.wanted != what {
            // One already turning does not stop for the wave.
            self.wait = if self.face < 1.0 { 0.0 } else { wait };
            self.wanted = what;
        }
    }

    pub fn shown(&self) -> &T {
        &self.shown
    }

    pub fn wanted(&self) -> &T {
        &self.wanted
    }

    pub fn face(&self) -> f32 {
        self.face
    }

    pub fn moving(&self) -> bool {
        self.face < 1.0 || self.shown != self.wanted
    }

    pub fn frame(&mut self, time: Duration) {
        let mut left = time.as_secs_f32();
        let waited = self.wait.min(left);
        self.wait -= waited;
        left -= waited;
        if self.shown != self.wanted && left > 0.0 {
            let used = (self.face * HALF).min(left);
            self.face -= used / HALF;
            left -= used;
            if self.face < 0.001 {
                self.shown = self.wanted.clone();
            }
        }
        if self.shown == self.wanted {
            self.face = (self.face + left / HALF).min(1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    #[test]
    fn it_changes_only_while_nobody_can_see_it() {
        let mut card = Flip::showing(1);
        card.turn_to(2, 0.0);
        let mut last = card.face();
        while *card.shown() == 1 {
            card.frame(FRAME);
            assert!(card.face() < last || *card.shown() == 2);
            last = card.face();
        }
        assert!(last < 0.25, "it changed at {last}");
        (0..10).for_each(|_| card.frame(FRAME));
        assert_eq!((card.face(), card.moving()), (1.0, false));
    }

    #[test]
    fn a_change_of_mind_turns_back_from_where_it_is() {
        let mut card = Flip::showing(1);
        card.turn_to(2, 0.0);
        (0..3).for_each(|_| card.frame(FRAME));
        let half = card.face();
        card.turn_to(1, 5.0);
        card.frame(FRAME);
        assert!(card.face() > half);
        assert_eq!(*card.shown(), 1);
    }

    #[test]
    fn it_waits_its_turn_in_the_wave_and_a_long_frame_loses_nothing() {
        let mut card = Flip::showing(1);
        card.turn_to(2, 0.1);
        card.frame(Duration::from_millis(90));
        assert_eq!(card.face(), 1.0);
        card.frame(Duration::from_secs(1));
        assert_eq!((*card.shown(), card.moving()), (2, false));
    }
}
