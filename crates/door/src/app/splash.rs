//! The splash: game art flipping inside the big B until Home is ready.

use super::*;
use crate::{SplashMoment, splash};
use std::time::Instant;

/// The splash starts without the games' art if it is not ready by now.
const ART_PATIENCE: Duration = Duration::from_millis(600);

/// How long before the splash ends Home is drawn behind it.
const HEAD_START: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Show {
    began: Option<Instant>,
    cuts: Vec<Cut>,
    /// Which of `cuts` is showing, and for which flip it was chosen.
    showing: usize,
    flip: usize,
    skipped: bool,
}

pub fn connect(door: &Door) {
    // The B is there from the first frame, still empty, as it is in the picture that the card shows before the door runs.
    door.set_splash(shown(slint::Image::default(), splash::at(Duration::ZERO)));
    door.on_skip_splash(|| with_app(|app| app.splash.skipped = true));
}

fn shown(art: slint::Image, moment: splash::Moment) -> SplashMoment {
    SplashMoment {
        art,
        b_scale: moment.b_scale,
        bite_scale: moment.bite_scale,
        bite_opacity: moment.bite_opacity,
        line_opacity: moment.line_opacity,
    }
}

impl App {
    pub(super) fn stock_splash(&mut self) {
        let art = self.stock.splash.iter();
        self.splash.cuts = art.map(|p| Cut::logo(Source::File(p.image.path.clone()), p.crop)).collect();
        for n in (0..self.splash.cuts.len()).rev() {
            self.pictures.get(&self.splash.cuts[n]);
        }
    }

    /// True while the splash is on screen.
    pub(super) fn splash_frame(&mut self, now: Instant) -> bool {
        let Some(door) = self.door().filter(Door::get_splash_shown) else { return false };
        if self.stage.now() != Kind::Splash {
            if !self.stage.moving() && !self.stopped() {
                door.set_splash_shown(false);
                self.splash.cuts.clear();
                return false;
            }
            if self.stage.now() != Kind::Home {
                door.set_home_arriving(self.stage.away());
            }
        }
        if self.splash.began.is_none() {
            let waited = self.began.elapsed() > ART_PATIENCE;
            if !self.art_ready(0) && !waited {
                return true;
            }
            self.splash.began = Some(now);
        }
        let time = self.splash.began.map_or(Duration::ZERO, |began| now - began);
        #[cfg(feature = "dev")]
        let time = if let Some(crate::dev::Jump::Splash(moment)) = self.jump { moment } else { time };
        let moment = splash::at(time);
        self.flip(moment.flip);
        let art = self.splash.cuts.get(self.splash.showing).cloned().and_then(|cut| self.pictures.get(&cut));
        door.set_splash(shown(art.unwrap_or_default(), moment));
        let waiting = self.stage.now() == Kind::Splash && self.home_ready() && !self.stopped();
        if waiting && time >= splash::END.saturating_sub(HEAD_START) && !door.get_home_behind() {
            self.show_home();
            door.set_home_behind(true);
        }
        if waiting && (time >= splash::END || self.splash.skipped) {
            self.nav.open(Screen::Home);
            door.set_home_behind(false);
            if self.kind() == Kind::Home {
                self.home.arrive();
                self.place_home();
            }
            self.arrive();
            self.catch_up();
        }
        true
    }

    fn art_ready(&mut self, n: usize) -> bool {
        self.splash.cuts.get(n).cloned().is_some_and(|cut| self.pictures.get(&cut).is_some())
    }

    /// Goes on to the next art that is ready. With none of the games' art on the card, Craig's paintings flip.
    fn flip(&mut self, flip: usize) {
        let all = self.splash.cuts.len();
        if all == 0 || self.splash.cuts.iter().all(|c| self.pictures.decided(c)) && !(0..all).any(|n| self.art_ready(n))
        {
            self.splash.cuts = paintings();
            self.splash.showing = 0;
        }
        if flip != self.splash.flip {
            self.splash.flip = flip;
            let all = self.splash.cuts.len();
            let showing = self.splash.showing;
            let next = (1..=all).map(|n| (showing + n) % all).find(|&n| self.art_ready(n));
            self.splash.showing = next.unwrap_or(showing);
        }
    }

    #[cfg(feature = "dev")]
    fn stopped(&self) -> bool {
        matches!(self.jump, Some(crate::dev::Jump::Splash(_) | crate::dev::Jump::Arriving(_)))
    }

    #[cfg(not(feature = "dev"))]
    fn stopped(&self) -> bool {
        false
    }
}

/// Craig's paintings inside the B, for a card with no downloaded art. From dark to light and back.
fn paintings() -> Vec<Cut> {
    let part = |source, left, top, right, bottom| Cut::logo(source, Crop { left, top, right, bottom });
    vec![
        part(Source::Arcade, 0.0, 0.0, 1.0, 0.9),
        part(Source::Painting(System::Naomi2), 0.0, 0.05, 0.7, 1.0),
        part(Source::Painting(System::Triforce), 0.25, 0.0, 1.0, 1.0),
        part(Source::Painting(System::Atomiswave), 0.25, 0.05, 0.95, 1.0),
        part(Source::Painting(System::Naomi), 0.0, 0.0, 0.8, 1.0),
        part(Source::Painting(System::Chihiro), 0.1, 0.1, 0.9, 1.0),
    ]
}
