//! Home: Craig's paintings, the games playing beside them, and what is on the cabinet.

use super::*;
use crate::{
    CabinetNote, CabinetStrip, SystemFace, SystemPlace,
    home::{self, Home},
    trip::{self, Strip},
};
use booty_library::{Filter, Game};
use std::collections::HashMap;

/// A system with no clips shows each of its games' pictures for this long.
const STILL_TIME: Duration = Duration::from_secs(4);

pub struct HomeScreen {
    home: Home,
    places: Rc<VecModel<SystemPlace>>,
    faces: Rc<VecModel<SystemFace>>,
    /// The games playing one after another in the pulled-out system.
    reel: Vec<usize>,
    has_clips: bool,
    /// Where each system got to, so coming back shows something new.
    at: HashMap<System, usize>,
    timer: Timer,
}

pub fn connect(door: &Door) {
    door.on_system_tapped(|n| with_app(|app| app.system_tapped(n as usize)));
    door.on_all_tapped(|| with_app(App::open_all));
    door.on_random_tapped(|| with_app(App::random));
    door.on_strip_tapped(|| with_app(|app| app.open(Screen::Cabinet)));
    door.on_favorites_tapped(|| with_app(|app| app.open(Screen::Favorites)));
    door.on_settings_tapped(|| with_app(|app| app.open(Screen::Settings)));
}

impl HomeScreen {
    pub fn new(door: &Door) -> Self {
        let (places, faces) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()));
        door.set_system_places(places.clone().into());
        door.set_systems(faces.clone().into());
        Self {
            home: Home::new(0),
            places,
            faces,
            reel: Vec::new(),
            has_clips: false,
            at: HashMap::new(),
            timer: Timer::default(),
        }
    }

    pub fn restock(&mut self, stock: &Stock) {
        if self.home.places().count() != stock.systems.len() {
            self.home = Home::new(stock.systems.len());
        }
    }

    pub fn arrive(&mut self) {
        self.home.arrive();
    }

    pub fn is_arriving(&self) -> bool {
        self.home.arriving() > 0.0
    }
}

impl App {
    /// Everything Home shows is loaded, or known to be missing.
    pub(super) fn home_ready(&self) -> bool {
        let painted = |s: &booty_library::SystemShelf| self.pictures.decided(&painting(s.system));
        self.is_stocked && self.stock.systems.iter().all(painted)
    }

    pub(super) fn show_home(&mut self) {
        let Some(door) = self.door() else { return };
        let closed = home::closed_width(self.stock.systems.len());
        let large = !self.stock.is_small();
        let mut faces = Vec::new();
        for shelf in &self.stock.systems {
            let years = shelf.years.filter(|_| large).unwrap_or_default();
            let detail = Cut::new(Source::Painting(shelf.system), shelf.foot, closed.round().max(1.0) as u32, 200);
            faces.push(SystemFace {
                name: shelf.name.to_uppercase().into(),
                fill: color(shelf.colors.field),
                text_color: color(shelf.colors.text),
                games: shelf.games as i32,
                first_year: years.0.into(),
                last_year: years.1.into(),
                painting: self.pictures.get(&painting(shelf.system)).unwrap_or_default(),
                telling: telling(shelf.system),
                detail: self.pictures.get(&detail).unwrap_or_default(),
            });
        }
        door.set_closed_width(closed);
        door.set_games(self.stock.games.len() as i32);
        door.set_favorites(self.stock.favorites.len() as i32);
        update(&self.home.faces, faces);
        self.place_home();
        self.show_reel();
    }

    pub(super) fn place_home(&mut self) {
        let Some(door) = self.door() else { return };
        let places = self.home.home.places().map(|p| SystemPlace { x: p.x, width: p.width, open: p.open }).collect();
        update(&self.home.places, places);
        door.set_pulled(self.home.home.pulled() as i32);
        #[cfg(feature = "dev")]
        if let Some(crate::dev::Jump::Arriving(left)) = self.jump {
            return door.set_home_arriving(left);
        }
        door.set_home_arriving(self.home.home.arriving());
    }

    pub(super) fn home_frame(&mut self, time: Duration) -> bool {
        if !self.home.home.moving() {
            return false;
        }
        self.home.home.frame(time);
        self.place_home();
        if !self.home.is_arriving() && self.stage.upper() == Kind::Home {
            self.stage.arrived();
            self.place_stage();
        }
        true
    }

    fn pulled_system(&self) -> Option<System> {
        self.stock.systems.get(self.home.home.pulled()).map(|s| s.system)
    }

    fn system_tapped(&mut self, n: usize) {
        if n == self.home.home.pulled() {
            if let Some(system) = self.pulled_system() {
                self.open(Screen::System(system));
            }
        } else {
            self.pull(n);
        }
    }

    pub(super) fn pull(&mut self, n: usize) {
        self.home.home.pull(n);
        self.show_reel();
        self.place_home();
        self.choose_clip();
        self.wake();
    }

    /// Everything: a wall of covers when they all fit, or else titles by letter.
    pub(super) fn open_all(&mut self) {
        let screen = if self.stock.is_small() { Screen::Wall } else { Screen::List(None) };
        self.open(screen);
    }

    /// Fills the pulled-out system's block with its games: the ones with clips, or else the ones with pictures.
    fn show_reel(&mut self) {
        let Some(system) = self.pulled_system() else { return };
        let (games, has_clips) = self.to_watch(Some(system));
        (self.home.reel, self.home.has_clips) = (games, has_clips);
        let at = self.home.at.get(&system).copied().unwrap_or(0);
        self.show_reel_at(at);
        if self.home.has_clips {
            self.home.timer.stop();
        } else if !self.home.timer.running() {
            self.home.timer.start(TimerMode::Repeated, STILL_TIME, || with_app(App::next_still));
        }
    }

    /// The games of a system, or of all, that have something to watch, and whether that is clips.
    pub(super) fn to_watch(&self, system: Option<System>) -> (Vec<usize>, bool) {
        let members = self.stock.members(&Filter { system, ..Filter::default() });
        let having = |has: fn(&GamePage) -> bool| -> Vec<usize> {
            members.iter().copied().filter(|&n| has(&self.stock.games[n])).collect()
        };
        let clips = having(|page| page.game.clip.is_some());
        if clips.is_empty() { (having(|page| stock::still(page).is_some()), false) } else { (clips, true) }
    }

    fn next_still(&mut self) {
        if self.stage.now() == Kind::Home
            && let Some(at) = self.pulled_system().map(|s| self.home.at.get(&s).copied().unwrap_or(0))
        {
            self.show_reel_at(at + 1);
        }
    }

    /// The clip of this game has begun.
    pub(super) fn reel_to(&mut self, game: usize) {
        if let Some(at) = self.home.reel.iter().position(|&g| g == game) {
            self.show_reel_at(at);
        }
    }

    fn show_reel_at(&mut self, at: usize) {
        let (Some(door), Some(system)) = (self.door(), self.pulled_system()) else { return };
        let all = self.home.reel.len();
        door.set_has_reel(all > 0);
        if all == 0 {
            return;
        }
        let at = at % all;
        self.home.at.insert(system, at);
        let (width, height) = self.reel_size();
        let (now, next) = (self.home.reel[at], self.home.reel[(at + 1) % all]);
        self.first_frame(next, width, height);
        let still = self.first_frame(now, width, height);
        door.set_reel_game(now as i32);
        door.set_reel_still(still);
    }

    pub(super) fn home_reel(&self) -> Option<Reel> {
        if self.home.home.moving() {
            return None;
        }
        let (width, height) = self.reel_size();
        let at = self.pulled_system().and_then(|s| self.home.at.get(&s).copied()).unwrap_or(0);
        let games = if self.home.has_clips { self.home.reel.clone() } else { Vec::new() };
        Some(Reel { games, at, width, height })
    }

    /// The reel fills the height below the painting, at 4:3.
    fn reel_size(&self) -> (u32, u32) {
        let strip = if trip::strip(self.state.as_ref()).is_some() { 88.0 } else { 0.0 };
        let height = screen::tall() - 512.0 - strip;
        ((height * 4.0 / 3.0).round() as u32, height as u32)
    }

    pub(super) fn show_strip(&mut self) {
        let Some(door) = self.door() else { return };
        let state = self.state.take();
        let strip = trip::strip(state.as_ref()).map(|strip| {
            let (note, game, percent) = match strip {
                Strip::OnTheCabinet(game) => (CabinetNote::OnTheCabinet, game, 0),
                Strip::Loading(game, percent) => (CabinetNote::Loading, game, percent),
                Strip::Checking(game) => (CabinetNote::Checking, game, 0),
            };
            let known = self.stock.find_sent(game).and_then(|n| self.stock.game(n)).cloned();
            let bare = self.detail(known.as_ref().and_then(|g| g.system), 88, 88);
            let square = known.as_ref().and_then(|g| g.square.as_ref()).map(|p| Cut::of(p, 88, 88));
            let look = self.look_of(game);
            CabinetStrip {
                shown: true,
                title: known.as_ref().map_or_else(|| game.title.to_uppercase(), full_title).into(),
                picture: self.pictures.get_or(square, bare).unwrap_or_default(),
                fill: if known.is_some() { darker(look.field, 0.3) } else { look.field },
                text_color: look.text_color,
                note,
                percent: percent.into(),
            }
        });
        self.state = state;
        door.set_strip(strip.unwrap_or_default());
    }
}

fn full_title(game: &Game) -> String {
    let parts = [game.main_title.as_str(), game.rest_of_title.as_str()];
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ").to_uppercase()
}

/// Where a painting's most telling part starts, in pixels of the painting at 768 wide.
fn telling(system: System) -> f32 {
    match system {
        System::Naomi | System::Naomi2 => 0.0,
        System::Triforce => 300.0,
        System::Chihiro => 100.0,
        System::Atomiswave => 400.0,
    }
}

fn painting(system: System) -> Cut {
    Cut::new(Source::Painting(system), WHOLE, 768, 512)
}
