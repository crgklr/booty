//! Joins the screens to everything behind them. Runs on the drawing thread and never waits for anything.

use crate::{
    BookFace, BookPlace, CabinetNote, CabinetStrip, Clip, Door, Ink, Lit, Motion, SplashMoment, SystemFace,
    SystemPlace, cabinet,
    catalog::{Catalog, Game, Library, Part, Set, system_name},
    home::{self, Home},
    ink,
    meter::Meter,
    nav::{Nav, Screen},
    pictures::{Cut, Pictures, Source},
    shelf::{self, Ask, Shelf, Target},
    splash, video,
};
use booty_proto::{State, System};
use slint::{
    Color, ComponentHandle, Model, RenderingState, SharedString, Timer, TimerMode, VecModel,
    private_unstable_api::re_exports::PointerEventKind,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

/// A system with no clips shows each of its games' pictures for this long.
const STILL_TIME: Duration = Duration::from_secs(4);
/// The splash starts without the games' art if it is not ready by now.
const ART_PATIENCE: Duration = Duration::from_millis(600);

thread_local! {
    /// The one app, for callbacks that arrive from other threads.
    static APP: RefCell<Option<Rc<RefCell<App>>>> = const { RefCell::new(None) };
}

fn with_app(act: impl FnOnce(&mut App)) {
    if let Some(app) = APP.with_borrow(Clone::clone) {
        act(&mut app.borrow_mut());
    }
}

/// Runs something on the drawing thread, from any thread.
fn later(act: impl FnOnce(&mut App) + Send + 'static) {
    // Fails only when the door is closing, and then there is nothing left to do.
    let _ = slint::invoke_from_event_loop(move || with_app(act));
}

pub fn run() -> anyhow::Result<()> {
    let library = library()?;
    let door = Door::new()?;
    let app = Rc::new(RefCell::new(App::new(&door)?));
    APP.set(Some(app));
    connect(&door);
    draw(&door)?;
    prepare_video()?;
    listen()?;
    load(library)?;
    let result = door.run();
    APP.take();
    Ok(result?)
}

#[cfg(feature = "dev")]
fn library() -> anyhow::Result<Box<dyn Library>> {
    Ok(Box::new(crate::dev::DevLibrary))
}

#[cfg(not(feature = "dev"))]
fn library() -> anyhow::Result<Box<dyn Library>> {
    anyhow::bail!("this build has no library: the library crate has not been joined to the door yet")
}

fn load(mut library: Box<dyn Library>) -> std::io::Result<()> {
    thread::Builder::new().name("library".into()).spawn(move || {
        let mut catalog = library.load().unwrap_or_else(|e| {
            log::error!("the library cannot be read: {e:#}");
            Catalog::default()
        });
        catalog.forget_missing_art();
        later(move |app| app.loaded(catalog));
    })?;
    Ok(())
}

/// Reads GStreamer's list of plugins, which takes seconds the first time, while the splash is already running.
fn prepare_video() -> std::io::Result<()> {
    if std::env::var("BOOTY_VIDEO").is_ok_and(|v| v == "none") {
        return Ok(());
    }
    thread::Builder::new().name("video start".into()).spawn(|| match video::prepare() {
        Ok(()) => later(|app| {
            app.video_ready = true;
            app.redraw();
        }),
        Err(e) => log::error!("no video: {e:#}"),
    })?;
    Ok(())
}

fn listen() -> anyhow::Result<()> {
    let heard = |state| {
        later(move |app| {
            app.state = state;
            app.show_strip();
        })
    };
    #[cfg(feature = "dev")]
    if crate::dev::cabinet(heard)? {
        return Ok(());
    }
    let socket = std::env::var_os("BOOTY_SOCKET").map_or_else(|| booty_proto::DEFAULT_SOCKET.into(), PathBuf::from);
    cabinet::listen(socket, heard)?;
    Ok(())
}

fn connect(door: &Door) {
    let measured = Rc::new(ink::Ink::default());
    let known = measured.clone();
    door.global::<Ink>().on_width(move |text, face| known.of(&text, face).width);
    door.global::<Ink>().on_left(move |text, face| measured.of(&text, face).left);
    door.global::<Motion>().on_frame(|| with_app(App::frame));
    door.on_skip_splash(|| with_app(|app| app.splash.skipped = true));
    door.on_system_tapped(|n| with_app(|app| app.system_tapped(n as usize)));
    door.on_all_tapped(|| with_app(|app| app.open_shelf(Set::All, 0)));
    door.on_random_tapped(|| with_app(App::random));
    door.on_strip_tapped(|| with_app(App::strip_tapped));
    door.on_shelf_touched(|kind, x, y| with_app(|app| app.shelf_touched(kind, x, y)));
}

/// Sets up what happens around each drawing of the screen: video frames and the frame counter.
fn draw(door: &Door) -> anyhow::Result<()> {
    let weak = door.as_weak();
    let mut meter = Meter::from_environment();
    door.window()
        .set_rendering_notifier(move |state, api| {
            let Some(door) = weak.upgrade() else { return };
            match state {
                RenderingState::BeforeRendering => {
                    with_app(|app| app.start_player(api));
                    if let Some(meter) = &mut meter {
                        meter.before();
                    }
                    let mut fresh = false;
                    with_app(|app| fresh = app.show_clip_frame());
                    if let Some(meter) = meter.as_mut().filter(|_| fresh) {
                        meter.clip_frame();
                    }
                }
                RenderingState::AfterRendering => {
                    if let Some(text) = meter.as_mut().and_then(Meter::after) {
                        log::info!("{text}");
                        door.set_meter(text.into());
                    }
                }
                RenderingState::RenderingTeardown => with_app(|app| app.player = None),
                _ => {}
            }
        })
        .map_err(|e| anyhow::anyhow!("no way to draw video: {e}"))
}

struct App {
    door: slint::Weak<Door>,
    began: Instant,
    last_frame: Option<Instant>,
    nav: Nav,
    catalog: Option<Catalog>,
    state: Option<State>,
    pictures: Pictures,
    /// GStreamer is ready and the player has not started yet.
    video_ready: bool,
    player: Option<video::Player>,
    /// What the player was last told to play.
    playing: Vec<PathBuf>,
    splash: SplashShow,
    home: Home,
    system_places: Rc<VecModel<SystemPlace>>,
    reel: Reel,
    shelf: Option<OpenShelf>,
    faces: Rc<VecModel<BookFace>>,
    places: Rc<VecModel<BookPlace>>,
    /// Holds a screen still for its picture.
    #[cfg(feature = "dev")]
    jump: Option<crate::dev::Jump>,
}

#[derive(Default)]
struct SplashShow {
    began: Option<Instant>,
    cuts: Vec<Cut>,
    /// Which of `cuts` is showing, and for which flip it was chosen.
    showing: usize,
    flip: usize,
    skipped: bool,
}

/// The games playing one after another in the pulled-out system.
#[derive(Default)]
struct Reel {
    games: Vec<usize>,
    /// Where each system got to, so coming back shows something new.
    at: HashMap<System, usize>,
    has_clips: bool,
    timer: Timer,
}

struct OpenShelf {
    shelf: Shelf,
    /// The games on it, as positions in the catalog.
    members: Vec<usize>,
    /// Which book each row of the model shows, and whether it has its large picture.
    rows: [Option<(i64, bool)>; shelf::BOOKS],
    /// The books are still flying in.
    entering: bool,
}

impl App {
    fn new(door: &Door) -> anyhow::Result<Self> {
        let system_places = Rc::new(VecModel::default());
        door.set_system_places(system_places.clone().into());
        let empty = BookFace { game: -1, ..Default::default() };
        let faces = Rc::new(VecModel::from(vec![empty; shelf::BOOKS]));
        door.set_faces(faces.clone().into());
        let places = Rc::new(VecModel::from(vec![BookPlace::default(); shelf::BOOKS]));
        door.set_places(places.clone().into());
        let mut app = Self {
            door: door.as_weak(),
            began: Instant::now(),
            last_frame: None,
            nav: Nav::new(),
            catalog: None,
            state: None,
            pictures: Pictures::new(|| later(App::pictures_arrived))?,
            player: None,
            playing: Vec::new(),
            splash: SplashShow::default(),
            home: Home::new(0),
            system_places,
            video_ready: false,
            reel: Reel::default(),
            shelf: None,
            faces,
            places,
            #[cfg(feature = "dev")]
            jump: crate::dev::jump()?,
        };
        app.wake();
        Ok(app)
    }

    fn door(&self) -> Option<Door> {
        self.door.upgrade()
    }

    fn game(&self, n: usize) -> Option<&Game> {
        self.catalog.as_ref()?.games.get(n)
    }

    // ---- what arrives from other threads

    fn loaded(&mut self, catalog: Catalog) {
        self.splash.cuts = catalog.splash.iter().map(|p| Cut::logo(Source::File(p.path.clone()), p.part)).collect();
        self.home = Home::new(catalog.systems.len());
        self.catalog = Some(catalog);
        // The newest request is served first, so what is needed soonest is asked for last.
        self.show_home();
        for n in (0..self.splash.cuts.len()).rev() {
            self.pictures.get(&self.splash.cuts[n]);
        }
        self.show_strip();
        #[cfg(feature = "dev")]
        self.jump();
    }

    fn pictures_arrived(&mut self) {
        self.pictures.collect();
        self.show_home();
        self.show_strip();
        if let Some(open) = &mut self.shelf {
            open.rows = Default::default();
        }
        self.show_shelf();
    }

    /// Starts the player once GStreamer is ready. It needs the screen's graphics context, so only drawing can do it.
    fn start_player(&mut self, api: &slint::GraphicsAPI) {
        if !std::mem::take(&mut self.video_ready) {
            return;
        }
        let shared = if std::env::var("BOOTY_VIDEO").is_ok_and(|v| v == "pixels") {
            None
        } else {
            video::Shared::from_screen(api)
                .inspect_err(|e| log::warn!("clips will be copied through memory: {e:#}"))
                .ok()
        };
        log::info!("clips reach the screen as {}", if shared.is_some() { "textures" } else { "pixels" });
        self.player =
            video::Player::new(shared, || later(App::redraw)).inspect_err(|e| log::error!("no video: {e:#}")).ok();
        self.playing.clear();
        self.choose_clip();
    }

    fn redraw(&mut self) {
        if let Some(door) = self.door() {
            door.window().request_redraw();
        }
    }

    /// Puts the newest video frame on screen. True if there was one.
    fn show_clip_frame(&mut self) -> bool {
        let Some((clip, image)) = self.player.as_mut().and_then(video::Player::take) else { return false };
        let games = self.catalog.iter().flat_map(|c| &c.games);
        let game = games.enumerate().find(|(_, g)| g.clip.as_ref() == Some(&clip)).map(|(n, _)| n);
        let (Some(door), Some(game)) = (self.door(), game.filter(|_| self.playing.contains(&clip))) else {
            return false;
        };
        door.global::<Clip>().set_frame(image);
        door.global::<Clip>().set_game(game as i32);
        if let Some(at) = self.reel.games.iter().position(|&g| g == game)
            && self.nav.now() == Screen::Home
            && door.get_reel_game() != game as i32
        {
            self.reel_to(at);
        }
        true
    }

    // ---- motion

    /// Makes the next frame come, and the ones after it for as long as something moves.
    fn wake(&mut self) {
        if let Some(door) = self.door()
            && !door.global::<Motion>().get_running()
        {
            self.last_frame = None;
            door.global::<Motion>().set_running(true);
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let time = self.last_frame.replace(now).map_or(Duration::from_millis(16), |last| now - last);
        let mut moving = self.splash_frame(now);
        if self.home.moving() {
            self.home.frame(time);
            self.place_home();
            moving = true;
        }
        moving |= self.shelf_frame(time);
        self.choose_clip();
        if let Some(door) = self.door()
            && !moving
        {
            door.global::<Motion>().set_running(false);
        }
    }

    // ---- the splash

    /// True while the splash is on screen.
    fn splash_frame(&mut self, now: Instant) -> bool {
        let Some(door) = self.door().filter(Door::get_splash_shown) else { return false };
        if self.nav.now() != Screen::Splash && self.home.arriving() == 0.0 && !self.stopped() {
            door.set_splash_shown(false);
            self.splash.cuts.clear();
            return false;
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
        door.set_splash(SplashMoment {
            art: art.unwrap_or_default(),
            b_scale: moment.b_scale,
            bite_scale: moment.bite_scale,
            bite_opacity: moment.bite_opacity,
            line_opacity: moment.line_opacity,
        });
        let over = time >= splash::END || self.splash.skipped;
        if self.nav.now() == Screen::Splash && over && self.home_ready() && !self.stopped() {
            self.nav.open(Screen::Home);
            self.home.arrive();
            self.place_home();
            door.set_home_shown(true);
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

    // ---- Home

    /// Everything Home shows is loaded, or known to be missing.
    fn home_ready(&self) -> bool {
        self.catalog.as_ref().is_some_and(|c| c.systems.iter().all(|s| self.pictures.decided(&painting(s.system))))
    }

    fn show_home(&mut self) {
        let (Some(door), Some(catalog)) = (self.door(), self.catalog.take()) else { return };
        let closed = home::closed_width(catalog.systems.len());
        let large = catalog.games.len() > 15;
        let faces: Vec<SystemFace> = catalog
            .systems
            .iter()
            .map(|entry| {
                let look = system_look(entry.system);
                let years = entry.years.filter(|_| large).unwrap_or_default();
                let detail = Cut::new(Source::Painting(entry.system), look.detail, closed.round().max(1.0) as u32, 200);
                SystemFace {
                    name: system_name(entry.system).into(),
                    fill: color(look.fill),
                    text_color: color(look.text),
                    games: catalog.count(Set::System(entry.system)) as i32,
                    first_year: years.0.into(),
                    last_year: years.1.into(),
                    painting: self.pictures.get(&painting(entry.system)).unwrap_or_default(),
                    telling: look.telling,
                    detail: self.pictures.get(&detail).unwrap_or_default(),
                }
            })
            .collect();
        door.set_closed_width(closed);
        door.set_games(catalog.games.len() as i32);
        door.set_favorites(catalog.favorites() as i32);
        self.catalog = Some(catalog);
        door.set_systems(Rc::new(VecModel::from(faces)).into());
        self.place_home();
        self.show_reel();
    }

    fn place_home(&mut self) {
        let Some(door) = self.door() else { return };
        let places: Vec<_> = self.home.places().map(|p| SystemPlace { x: p.x, width: p.width, open: p.open }).collect();
        if places.len() == self.system_places.row_count() {
            for (n, place) in places.into_iter().enumerate() {
                if self.system_places.row_data(n).as_ref() != Some(&place) {
                    self.system_places.set_row_data(n, place);
                }
            }
        } else {
            self.system_places.set_vec(places);
        }
        door.set_pulled(self.home.pulled() as i32);
        #[cfg(feature = "dev")]
        if let Some(crate::dev::Jump::Arriving(left)) = self.jump {
            return door.set_home_arriving(left);
        }
        door.set_home_arriving(self.home.arriving());
    }

    fn pulled_system(&self) -> Option<System> {
        self.catalog.as_ref()?.systems.get(self.home.pulled()).map(|s| s.system)
    }

    fn system_tapped(&mut self, n: usize) {
        if n == self.home.pulled() {
            if let Some(system) = self.pulled_system() {
                self.open_shelf(Set::System(system), 0);
            }
        } else {
            self.pull(n);
        }
    }

    fn pull(&mut self, n: usize) {
        self.home.pull(n);
        self.show_reel();
        self.place_home();
        self.choose_clip();
        self.wake();
    }

    /// Fills the pulled-out system's block with its games: the ones with clips, or else the ones with pictures.
    fn show_reel(&mut self) {
        let (Some(system), Some(catalog)) = (self.pulled_system(), &self.catalog) else { return };
        let members = catalog.members(Set::System(system));
        let having = |has: fn(&Game) -> bool| -> Vec<usize> {
            members.iter().copied().filter(|&n| has(&catalog.games[n])).collect()
        };
        let clips = having(|g| g.clip.is_some());
        self.reel.has_clips = !clips.is_empty();
        self.reel.games = if self.reel.has_clips { clips } else { having(|g| g.still.is_some()) };
        let at = self.reel.at.get(&system).copied().unwrap_or(0);
        self.reel_to(at);
        if self.reel.has_clips {
            self.reel.timer.stop();
        } else if !self.reel.timer.running() {
            self.reel.timer.start(TimerMode::Repeated, STILL_TIME, || with_app(App::next_still));
        }
    }

    fn next_still(&mut self) {
        if self.nav.now() == Screen::Home
            && let Some(at) = self.pulled_system().and_then(|s| self.reel.at.get(&s).copied())
        {
            self.reel_to(at + 1);
        }
    }

    fn reel_to(&mut self, at: usize) {
        let (Some(door), Some(system)) = (self.door(), self.pulled_system()) else { return };
        door.set_has_reel(!self.reel.games.is_empty());
        let all = self.reel.games.len();
        if all == 0 {
            return;
        }
        let at = at % all;
        self.reel.at.insert(system, at);
        let (width, height) = self.reel_size();
        let still = |app: &mut Self, at: usize| {
            let cut = Cut::of(app.game(app.reel.games[at % all])?.still.as_ref()?, width, height);
            app.pictures.get(&cut)
        };
        still(self, at + 1);
        let now = still(self, at);
        door.set_reel_game(self.reel.games[at] as i32);
        door.set_reel_still(now.unwrap_or_default());
    }

    /// The reel fills the height below the painting, at 4:3.
    fn reel_size(&self) -> (u32, u32) {
        if cabinet::strip(self.state.as_ref()).is_some() { (267, 200) } else { (384, 288) }
    }

    fn show_strip(&mut self) {
        let Some(door) = self.door() else { return };
        let state = self.state.take();
        let strip = cabinet::strip(state.as_ref()).map(|strip| {
            let (note, game, percent) = match strip {
                cabinet::Strip::OnTheCabinet(game) => (CabinetNote::OnTheCabinet, game, 0),
                cabinet::Strip::Loading(game, percent) => (CabinetNote::Loading, game, percent),
                cabinet::Strip::Checking(game) => (CabinetNote::Checking, game, 0),
            };
            let known = self.catalog.as_ref().and_then(|c| c.find(game.id).map(|n| c.games[n].clone()));
            let picture = known.as_ref().and_then(|g| {
                let bare = Cut::new(Source::Painting(g.system), system_look(g.system).detail, 88, 88);
                self.pictures.get_or(g.square.as_ref().map(|p| Cut::of(p, 88, 88)), bare)
            });
            let title = known.as_ref().map_or_else(|| game.title.to_uppercase(), full_title);
            CabinetStrip {
                shown: true,
                title: title.into(),
                picture: picture.unwrap_or_default(),
                fill: known.as_ref().map_or(color(0x3a363a), |g| darker(g.colors.field, 0.3)),
                text_color: known.as_ref().map_or(color(0xffffff), |g| color(g.colors.text)),
                note,
                percent: percent.into(),
            }
        });
        self.state = state;
        door.set_strip(strip.unwrap_or_default());
    }

    fn strip_tapped(&mut self) {
        let id = match cabinet::strip(self.state.as_ref()) {
            Some(cabinet::Strip::OnTheCabinet(g) | cabinet::Strip::Loading(g, _) | cabinet::Strip::Checking(g)) => g.id,
            None => return,
        };
        if let Some(game) = self.catalog.as_ref().and_then(|c| c.find(id)) {
            self.open_shelf(Set::All, game);
        }
    }

    // ---- the shelf

    /// Opens a set of games with one pulled out: `game`, a position in the catalog, or else the first.
    fn open_shelf(&mut self, set: Set, game: usize) {
        let (Some(door), Some(catalog)) = (self.door(), &self.catalog) else { return };
        let members = catalog.members(set);
        if members.is_empty() {
            return;
        }
        let open = members.iter().position(|&n| n == game).unwrap_or(0);
        let name = match set {
            Set::All => SharedString::new(),
            Set::System(system) => system_name(system).into(),
        };
        door.set_shelf_system(name);
        door.set_shelf_games(members.len() as i32);
        let shelf = Shelf::new(members.len(), open);
        self.shelf = Some(OpenShelf { shelf, members, rows: Default::default(), entering: true });
        self.nav.open(Screen::Shelf(set));
        self.show_shelf();
        door.set_shelf_passing(true);
        door.set_shelf_shown(true);
        self.wake();
    }

    fn random(&mut self) {
        let games = self.catalog.as_ref().map_or(0, |c| c.games.len());
        if games == 0 {
            return;
        }
        self.open_shelf(Set::All, any_below(games));
        let target = any_below(games);
        if let Some(open) = &mut self.shelf {
            open.shelf.spin_to(target);
        }
    }

    fn shelf_touched(&mut self, kind: PointerEventKind, x: f32, y: f32) {
        let now = self.began.elapsed();
        let Some(open) = self.shelf.as_mut().filter(|s| !s.shelf.is_away()) else { return };
        let ask = match kind {
            PointerEventKind::Down => {
                open.shelf.down(now, x, y);
                None
            }
            PointerEventKind::Move => {
                open.shelf.moved(now, x);
                None
            }
            PointerEventKind::Up => open.shelf.up(now),
            _ => {
                open.shelf.cancel();
                None
            }
        };
        if open.shelf.moving() {
            self.show_shelf();
            self.wake();
        }
        match ask {
            Some(Ask::Back) => self.back(),
            // The game page and sending come after the coordinator has seen the shelf.
            Some(Ask::More(_) | Ask::Play(_)) | None => {}
        }
    }

    fn back(&mut self) {
        self.nav.back();
        if let (Some(door), Some(open)) = (self.door(), &mut self.shelf) {
            open.shelf.leave();
            door.set_home_shown(true);
            door.set_shelf_passing(true);
        }
        self.wake();
    }

    /// True while the shelf is moving.
    fn shelf_frame(&mut self, time: Duration) -> bool {
        let Some(door) = self.door() else { return false };
        let Some(open) = self.shelf.as_mut().filter(|s| s.shelf.moving()) else { return false };
        open.shelf.frame(time);
        if open.shelf.gone() {
            self.shelf = None;
            door.set_shelf_shown(false);
            return true;
        }
        if open.entering && !open.shelf.moving() {
            open.entering = false;
            door.set_shelf_passing(false);
            door.set_home_shown(false);
        }
        self.show_shelf();
        true
    }

    fn show_shelf(&mut self) {
        let (Some(door), Some(mut open)) = (self.door(), self.shelf.take()) else { return };
        let chosen = open.shelf.chosen();
        for place in open.shelf.places() {
            let row = row_of(place.book);
            // Large pictures only for the open book and the two beside it.
            let large = (place.book - chosen).abs() <= 1 || place.open > 0.3;
            if open.rows[row] != Some((place.book, large)) {
                open.rows[row] = Some((place.book, large));
                let game = open.shelf.game(place.book).map(|n| open.members[n]);
                let face = self.book_face(game, large);
                self.faces.set_row_data(row, face);
            }
            let place = BookPlace { x: place.x, width: place.width, open: place.open };
            if self.places.row_data(row).as_ref() != Some(&place) {
                self.places.set_row_data(row, place);
            }
        }
        let (lit, book) = match open.shelf.pressed() {
            None => (Lit::None, None),
            Some(Target::Back) => (Lit::Back, None),
            Some(Target::Book(book)) => (Lit::Book, Some(book)),
            Some(Target::Play) => (Lit::Play, Some(chosen)),
            Some(Target::More) => (Lit::More, Some(chosen)),
        };
        door.set_lit(lit);
        door.set_lit_book(book.map_or(-1, |b| row_of(b) as i32));
        door.set_back_x(open.shelf.back_x());
        self.shelf = Some(open);
    }

    fn book_face(&mut self, game: Option<usize>, large: bool) -> BookFace {
        let Some((n, game)) = game.and_then(|n| Some((n, self.game(n)?.clone()))) else {
            return BookFace { game: -1, ..Default::default() };
        };
        // A game with no art stands on a detail of its own system, and shows the whole system when open.
        let bare = Cut::new(Source::Painting(game.system), system_look(game.system).detail, 96, 200);
        let foot = self.pictures.get_or(game.foot.as_ref().map(|p| Cut::of(p, 96, 200)), bare);
        let still = large.then(|| {
            let bare = Cut::new(Source::Painting(game.system), Part::WHOLE, 800, 600);
            self.pictures.get_or(game.still.as_ref().map(|p| Cut::of(p, 800, 600)), bare)
        });
        BookFace {
            game: n as i32,
            main_caps: game.main.to_uppercase().into(),
            rest_caps: game.rest.to_uppercase().into(),
            main: game.main.into(),
            rest: game.rest.into(),
            maker: game.maker.into(),
            year: game.year.unwrap_or_default().into(),
            field: color(game.colors.field),
            text_color: color(game.colors.text),
            accent: color(game.colors.accent),
            accent_text: color(game.colors.accent_text),
            foot: foot.unwrap_or_default(),
            still: still.flatten().unwrap_or_default(),
        }
    }

    // ---- the one clip

    /// Gives the player what the screen now wants. Clips wait for things to settle, so nothing starts mid-swipe.
    fn choose_clip(&mut self) {
        let clip_of = |app: &Self, n: usize| app.game(n).and_then(|g| g.clip.clone());
        let (clips, width, height) = match (self.nav.now(), &self.shelf) {
            (Screen::Shelf(_), Some(open)) => {
                if !open.shelf.arrived() {
                    return;
                }
                let game = open.shelf.chosen_game().map(|n| open.members[n]);
                (game.and_then(|n| clip_of(self, n)).into_iter().collect(), 800, 600)
            }
            (Screen::Home, _) if self.home.moving() => return,
            (Screen::Home, _) if self.reel.has_clips => {
                let at = self.pulled_system().and_then(|s| self.reel.at.get(&s).copied()).unwrap_or(0);
                let mut clips: Vec<_> = self.reel.games.iter().filter_map(|&n| clip_of(self, n)).collect();
                if clips.iter().all(|c| self.playing.contains(c)) && clips.len() == self.playing.len() {
                    return;
                }
                let first = at % clips.len().max(1);
                clips.rotate_left(first);
                let (width, height) = self.reel_size();
                (clips, width, height)
            }
            _ => (Vec::new(), 1, 1),
        };
        if let Some(player) = &self.player
            && clips != self.playing
        {
            if clips.is_empty() {
                player.stop();
            } else {
                player.play(video::Playlist { clips: clips.clone(), width, height });
            }
            self.playing = clips;
        }
    }

    // ---- for taking pictures

    #[cfg(feature = "dev")]
    fn stopped(&self) -> bool {
        matches!(self.jump, Some(crate::dev::Jump::Splash(_) | crate::dev::Jump::Arriving(_)))
    }

    #[cfg(not(feature = "dev"))]
    fn stopped(&self) -> bool {
        false
    }

    #[cfg(feature = "dev")]
    fn jump(&mut self) {
        use crate::dev::Jump;
        let (Some(jump), Some(door)) = (self.jump, self.door()) else { return };
        if matches!(jump, Jump::Splash(_)) {
            return;
        }
        self.nav.open(Screen::Home);
        door.set_home_shown(true);
        door.set_splash_shown(matches!(jump, Jump::Arriving(_)));
        match jump {
            Jump::Splash(_) => {}
            Jump::Arriving(_) => self.place_home(),
            Jump::Home(system) => {
                let systems = self.catalog.iter().flat_map(|c| &c.systems);
                if let Some(n) = systems.enumerate().find(|(_, s)| s.system == system).map(|(n, _)| n) {
                    self.pull(n);
                }
            }
            Jump::Shelf(set, id) => {
                let game = self.catalog.as_ref().and_then(|c| c.find(Some(id))).unwrap_or(0);
                self.open_shelf(set, game);
            }
        }
    }
}

/// Rows stay with their books while the shelf moves, so nothing on them is laid out again.
fn row_of(book: i64) -> usize {
    book.rem_euclid(shelf::BOOKS as i64) as usize
}

fn full_title(game: &Game) -> String {
    let parts = [game.main.as_str(), game.rest.as_str()];
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ").to_uppercase()
}

fn color(rgb: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | rgb)
}

fn darker(rgb: u32, by: f32) -> Color {
    let part = |shift: u32| (((rgb >> shift) & 0xff) as f32 * (1.0 - by)).round() as u8;
    Color::from_rgb_u8(part(16), part(8), part(0))
}

fn any_below(limit: usize) -> usize {
    use std::hash::{BuildHasher, RandomState};
    // Each RandomState is seeded by the system, which is all the chance a slot machine needs.
    (RandomState::new().hash_one(limit) % limit.max(1) as u64) as usize
}

struct SystemLook {
    fill: u32,
    text: u32,
    /// The part of the painting that still says which system it is, for a narrow block.
    detail: Part,
    /// Where the painting's most telling part starts, in pixels of the painting at 768 wide.
    telling: f32,
}

/// Colors and crops from the design. They belong to Craig's paintings, which ship with the door.
fn system_look(system: System) -> SystemLook {
    // Left, top and height in the painting's own 1536 x 1024, at 88 to 200.
    let detail = |x: f32, y: f32, height: f32| Part {
        left: x / 1536.0,
        top: y / 1024.0,
        width: height * 0.44 / 1536.0,
        height: height / 1024.0,
    };
    let (fill, text, detail, telling) = match system {
        System::Naomi => (0xf26b3a, 0x141014, detail(290.0, 180.0, 300.0), 0.0),
        System::Naomi2 => (0x4a2fc4, 0xffffff, detail(335.0, 330.0, 300.0), 0.0),
        System::Triforce => (0x1c66b8, 0xffffff, detail(800.0, 90.0, 330.0), 300.0),
        System::Chihiro => (0xddb45f, 0x141014, detail(700.0, 480.0, 500.0), 100.0),
        System::Atomiswave => (0xa9cdd8, 0x141014, detail(905.0, 390.0, 330.0), 400.0),
    };
    SystemLook { fill, text, detail, telling }
}

fn painting(system: System) -> Cut {
    Cut::new(Source::Painting(system), Part::WHOLE, 768, 512)
}

/// Craig's paintings inside the B, for a card with no downloaded art. From dark to light and back.
fn paintings() -> Vec<Cut> {
    let part = |source, left, top, width, height| Cut::logo(source, Part { left, top, width, height });
    vec![
        part(Source::Arcade, 0.0, 0.0, 1.0, 0.9),
        part(Source::Painting(System::Naomi2), 0.0, 0.05, 0.7, 0.95),
        part(Source::Painting(System::Triforce), 0.25, 0.0, 0.75, 1.0),
        part(Source::Painting(System::Atomiswave), 0.25, 0.05, 0.7, 0.95),
        part(Source::Painting(System::Naomi), 0.0, 0.0, 0.8, 1.0),
        part(Source::Painting(System::Chihiro), 0.1, 0.1, 0.8, 0.9),
    ]
}
