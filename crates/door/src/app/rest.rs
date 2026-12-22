//! When nobody is there: gameplay, then a dim screen, then a dark one. And Craig's Geese.

use super::*;
use crate::{
    IdleView,
    light::{self, Light, Rest},
    trip,
};

pub struct RestScreen {
    touched: Instant,
    rest: Rest,
    light: Light,
    /// Whether this screen's own light can be set. Assumed until a try fails.
    own_light: bool,
    /// What was last asked of the light, so it is not asked again each second.
    percent: Option<u8>,
    games: Vec<usize>,
    has_clips: bool,
    at: usize,
    seconds: u32,
}

/// Seconds each picture stays when there are no clips.
const STILL: u32 = 6;

impl RestScreen {
    pub fn new() -> std::io::Result<Self> {
        let light = Light::new(|works| {
            later(move |app| {
                if app.rest.own_light != works {
                    app.rest.own_light = works;
                    app.set_light();
                }
            });
        })?;
        Ok(Self {
            touched: Instant::now(),
            rest: Rest::Awake,
            light,
            own_light: true,
            percent: None,
            games: Vec::new(),
            has_clips: false,
            at: 0,
            seconds: 0,
        })
    }

    pub fn is_dark(&self) -> bool {
        self.rest == Rest::Off
    }
}

pub fn connect(door: &Door) {
    door.on_woken(|| with_app(App::woken));
}

impl App {
    /// Once a second.
    pub(super) fn tick(&mut self) {
        #[cfg(feature = "dev")]
        crate::dev::freeze(self.began.elapsed());
        self.keep_looking();
        self.watch_silence();
        self.watch_quiet();
    }

    /// Somebody is here.
    pub(super) fn touched(&mut self) {
        self.rest.touched = Instant::now();
        if let Some(meter) = &mut self.meter {
            meter.touched(self.rest.touched);
        }
    }

    #[cfg(feature = "dev")]
    pub(super) fn rest_for(&mut self, time: Duration) {
        self.rest.touched = self.rest.touched.checked_sub(time).unwrap_or(self.rest.touched);
    }

    fn woken(&mut self) {
        self.touched();
        self.watch_quiet();
    }

    fn watch_quiet(&mut self) {
        let loading = matches!(trip::strip(self.state.as_ref()), Some(s) if !matches!(s, trip::Strip::OnTheCabinet(_)));
        let on_cabinet = trip::strip(self.state.as_ref()).is_some();
        if loading || *self.nav.now() == Screen::Splash {
            // Someone is waiting for this.
            self.touched();
        }
        let quiet = self.rest.touched.elapsed();
        let mut rest = light::rest(quiet, self.times(), on_cabinet || self.stock.games.is_empty());
        let asking = matches!(self.kind(), Kind::Setup | Kind::Address | Kind::Name | Kind::ShutDown);
        if rest == Rest::Gameplay && asking {
            rest = Rest::Awake;
        }
        let idle = *self.nav.now() == Screen::Idle;
        if rest == Rest::Gameplay && !idle {
            self.open_idle();
        } else if rest == Rest::Awake && idle {
            self.back();
        }
        if idle && !self.rest.has_clips {
            self.rest.seconds += 1;
            if self.rest.seconds.is_multiple_of(STILL) {
                self.rest.at = (self.rest.at + 1) % self.rest.games.len().max(1);
                self.show_idle();
            }
        }
        if rest != self.rest.rest {
            self.rest.rest = rest;
            self.set_light();
            self.choose_clip();
        }
    }

    pub(super) fn set_light(&mut self) {
        let Some(door) = self.door() else { return };
        let (level, rest) = (self.brightness(), self.rest.rest);
        door.set_dimmed(light::shade(level, rest, self.rest.own_light));
        door.set_asleep(rest != Rest::Awake);
        let percent = light::percent(level, rest);
        if self.rest.percent.replace(percent) != Some(percent) {
            self.rest.light.set(percent);
        }
    }

    pub(super) fn open_idle(&mut self) {
        let (mut games, has_clips) = self.to_watch(None);
        // A different order each evening.
        for n in (1..games.len()).rev() {
            games.swap(n, any_below(n + 1));
        }
        (self.rest.games, self.rest.has_clips, self.rest.at) = (games, has_clips, 0);
        self.open(Screen::Idle);
    }

    pub(super) fn show_idle(&mut self) {
        let (Some(door), Some(&n)) = (self.door(), self.rest.games.get(self.rest.at)) else { return };
        let Some(name) = self.stock.game(n).map(|g| g.main_title.clone()) else { return };
        let view = door.global::<IdleView>();
        view.set_look(self.look(n));
        view.set_name(lines(self.ink.name_lines(&name)));
        view.set_still(self.first_frame(n, 1067, 800));
    }

    /// The clip of this game has begun.
    pub(super) fn idle_to(&mut self, game: usize) {
        if let Some(at) = self.rest.games.iter().position(|&n| n == game) {
            self.rest.at = at;
            self.show_idle();
        }
    }

    pub(super) fn idle_reel(&self) -> Option<Reel> {
        let games = if self.rest.has_clips { self.rest.games.clone() } else { Vec::new() };
        Some(Reel { games, at: self.rest.at, width: 1067, height: 800 })
    }

    // ---- Geese

    pub(super) fn geese(&mut self) -> ModelRc<slint::Image> {
        // He stands left of the middle of his picture, and all of him is in these 900 pixels.
        let part = Crop { left: 98.0 / 1280.0, ..WHOLE };
        let frames: Vec<_> =
            (0..2).filter_map(|n| self.pictures.get(&Cut::new(Source::Geese(n), part, 900, 800))).collect();
        // Both or neither, so he never stands still.
        model(if frames.len() == 2 { frames } else { Vec::new() })
    }

    pub(super) fn show_geese(&mut self) {
        if self.kind() != Kind::NoGames {
            return;
        }
        let geese = self.geese();
        if let Some(door) = self.door()
            && door.get_geese().row_count() != geese.row_count()
        {
            door.set_geese(geese);
        }
    }
}
