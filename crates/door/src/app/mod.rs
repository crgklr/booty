//! Joins the screens to everything behind them. Runs on the drawing thread and never waits for anything.
//!
//! Each file here fills one or two screens. This one holds what they share: what arrives from other threads, moving
//! between screens, and the one clip.

mod home;
#[cfg(feature = "dev")]
mod jump;
mod lists;
mod loading;
mod options;
mod owner;
mod page;
mod rest;
mod setup;
mod shelves;
mod splash;
mod system;
mod walls;

use crate::{
    Clip, Door, Ink, Kind, Look, Motion, Say,
    alive::Alive,
    cabinet::{Heard, Service},
    ink,
    meter::Meter,
    nav::{self, Nav, Screen},
    pictures::{Cut, Pictures, Source, WHOLE},
    screen, slam, start,
    stock::{self, Stock, Store},
    trip::Trips,
    video,
};
use booty_library::{Crop, GamePage, PlayId, System};
use booty_proto::State;
use slint::{ComponentHandle, Model, ModelRc, RenderingState, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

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
    let door = Door::new()?;
    fit(&door)?;
    start::reached("the screen is open");
    let app = Rc::new(RefCell::new(App::new(&door)?));
    APP.set(Some(app));
    connect(&door);
    with_app(|app| crate::connect_lettering(app.ink.clone(), &door.global::<Ink>()));
    #[cfg(feature = "dev")]
    door.global::<crate::Keep>().set_pictures(std::env::var_os("BOOTY_DEV_PLAIN").is_none());
    draw(&door)?;
    prepare_video()?;
    let service = listen()?;
    let store = open_library()?;
    with_app(|app| (app.service, app.store) = (Some(service), Some(store)));
    let clock = Timer::default();
    clock.start(TimerMode::Repeated, Duration::from_secs(1), || with_app(App::tick));
    let heart = Timer::default();
    if let Some(every) = APP.with_borrow(|app| Some(app.as_ref()?.borrow().alive.as_ref()?.every)) {
        heart.start(TimerMode::Repeated, every, || {
            with_app(|app| {
                if app.alive.as_mut().is_some_and(Alive::beat) {
                    app.redraw();
                }
            });
        });
    }
    let result = door.run();
    APP.take();
    Ok(result?)
}

/// Makes the door as large as the display, which is known as soon as there is a window on the Pi.
fn fit(door: &Door) -> anyhow::Result<()> {
    #[cfg(feature = "dev")]
    let size = crate::dev::size().unwrap_or_else(|| door.window().size());
    #[cfg(not(feature = "dev"))]
    let size = door.window().size();
    // A window on a desktop has no size until it is shown, and there the desktop decides.
    if size.width == 0 || size.height == 0 {
        return Ok(());
    }
    let (tall, scale_factor) = screen::fit(size.width, size.height);
    log::info!("the display is {}x{}: drawing 1280x{tall} at {scale_factor}", size.width, size.height);
    screen::set_tall(tall);
    door.global::<crate::Stage>().set_tall(tall);
    door.window().dispatch_event_with_result(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor })?;
    Ok(())
}

fn open_library() -> std::io::Result<Store> {
    let ready = |stock| later(move |app| app.stocked(stock));
    #[cfg(feature = "dev")]
    let store = Store::open(crate::dev::library, crate::dev::reader(), ready);
    #[cfg(not(feature = "dev"))]
    let store = Store::open(
        || Ok(booty_library::Library::open(booty_library::Places::from_env())?),
        Arc::new(booty_library::RomReader),
        ready,
    );
    store
}

/// Reads GStreamer's list of plugins, which takes seconds the first time, while the splash is already running.
fn prepare_video() -> std::io::Result<()> {
    if std::env::var("BOOTY_VIDEO").is_ok_and(|v| v == "none") {
        return Ok(());
    }
    thread::Builder::new().name("video start".into()).spawn(|| match video::prepare() {
        Ok(()) => later(|app| {
            start::reached("video is ready");
            app.video_ready = true;
            app.redraw();
        }),
        Err(e) => log::error!("no video: {e:#}"),
    })?;
    Ok(())
}

fn listen() -> anyhow::Result<Service> {
    let heard = |heard: Heard| later(move |app| app.hear(heard));
    #[cfg(feature = "dev")]
    if let Some(service) = crate::dev::cabinet(heard)? {
        return Ok(service);
    }
    let socket = std::env::var_os("BOOTY_SOCKET").map_or_else(|| booty_proto::DEFAULT_SOCKET.into(), PathBuf::from);
    Ok(crate::cabinet::connect(socket, heard)?)
}

fn connect(door: &Door) {
    door.global::<Motion>().on_frame(|| with_app(App::frame));
    door.global::<crate::Touch>().on_landed(|| with_app(App::touched));
    splash::connect(door);
    home::connect(door);
    system::connect(door);
    lists::connect(door);
    walls::connect(door);
    shelves::connect(door);
    page::connect(door);
    loading::connect(door);
    owner::connect(door);
    setup::connect(door);
    rest::connect(door);
}

/// Sets up what happens around each drawing of the screen: video frames and the frame counter.
fn draw(door: &Door) -> anyhow::Result<()> {
    let weak = door.as_weak();
    let first = OnceLock::new();
    door.window()
        .set_rendering_notifier(move |state, api| {
            let Some(door) = weak.upgrade() else { return };
            match state {
                RenderingState::BeforeRendering => {
                    with_app(|app| {
                        app.start_player(api);
                        if let Some(meter) = &mut app.meter {
                            meter.before(Instant::now());
                        }
                        let fresh = app.show_clip_frame();
                        if let Some(meter) = app.meter.as_mut().filter(|_| fresh) {
                            meter.clip_frame();
                        }
                    });
                }
                RenderingState::AfterRendering => {
                    start::reached_once(&first, "the first frame is drawn");
                    with_app(|app| {
                        if let Some(alive) = &mut app.alive {
                            alive.drawn();
                        }
                        app.measure(&door);
                    });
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
    stage: nav::Stage,
    /// Empty until the first look through the Games folder is done.
    stock: Stock,
    is_stocked: bool,
    store: Option<Store>,
    service: Option<Service>,
    state: Option<State>,
    trips: Trips,
    /// The send being written into the owner's history. Only the library's thread fills and empties it.
    play: Arc<Mutex<Option<PlayId>>>,
    pictures: Pictures,
    ink: Rc<ink::Ink>,
    /// GStreamer is ready and the player has not started yet.
    video_ready: bool,
    player: Option<video::Player>,
    playing: Vec<Playing>,
    splash: splash::Show,
    home: home::HomeScreen,
    system: system::SystemScreen,
    list: lists::ListScreen,
    wall: walls::WallScreen,
    shelf: shelves::ShelfScreen,
    page: page::PageScreen,
    loading: loading::LoadingScreen,
    owner: owner::OwnerScreens,
    setup: setup::SetupScreen,
    rest: rest::RestScreen,
    /// Set when systemd checks on the door.
    alive: Option<Alive>,
    /// Set to count frames.
    meter: Option<Meter>,
    /// The first clip was seen.
    clip_seen: OnceLock<()>,
    /// Holds a screen still for its picture.
    #[cfg(feature = "dev")]
    jump: Option<crate::dev::Jump>,
}

/// One clip the player was told to play, and whose it is.
#[derive(Debug, Clone, PartialEq)]
struct Playing {
    clip: video::Clip,
    game: usize,
}

/// What the screen wants played: these games in turn, starting with one of them.
struct Reel {
    games: Vec<usize>,
    at: usize,
    width: u32,
    height: u32,
}

impl Reel {
    fn one(game: usize, width: u32, height: u32) -> Self {
        Self { games: vec![game], at: 0, width, height }
    }
}

impl App {
    fn new(door: &Door) -> anyhow::Result<Self> {
        let mut app = Self {
            door: door.as_weak(),
            began: Instant::now(),
            last_frame: None,
            nav: Nav::new(),
            stage: nav::Stage::new(),
            stock: Stock::default(),
            is_stocked: false,
            store: None,
            service: None,
            state: None,
            trips: Trips::default(),
            play: Arc::default(),
            pictures: Pictures::new(|| later(App::pictures_arrived))?,
            ink: Rc::default(),
            video_ready: false,
            player: None,
            playing: Vec::new(),
            splash: splash::Show::default(),
            home: home::HomeScreen::new(door),
            system: system::SystemScreen::default(),
            list: lists::ListScreen::default(),
            wall: walls::WallScreen::default(),
            shelf: shelves::ShelfScreen::new(door),
            page: page::PageScreen::default(),
            loading: loading::LoadingScreen::default(),
            owner: owner::OwnerScreens::default(),
            setup: setup::SetupScreen::default(),
            rest: rest::RestScreen::new()?,
            alive: Alive::from_environment(),
            meter: Meter::from_environment(),
            clip_seen: OnceLock::new(),
            #[cfg(feature = "dev")]
            jump: crate::dev::jump()?,
        };
        app.wake();
        Ok(app)
    }

    fn door(&self) -> Option<Door> {
        self.door.upgrade()
    }

    // ---- what arrives from other threads

    /// The shelf as it is now: after the scan, and again whenever a scan finds something.
    fn stocked(&mut self, stock: Stock) {
        let first = !std::mem::replace(&mut self.is_stocked, true);
        if first {
            start::reached("the games are known");
        }
        if !first && stock == self.stock {
            return;
        }
        let open = self.shelf.open_game().and_then(|n| self.stock.game(n)).map(|g| g.key.clone());
        self.stock = stock;
        self.note_loaded();
        self.nav.keep_games(|key| self.stock.find(key).is_some());
        self.home.restock(&self.stock);
        // The newest picture asked for is made first, so what is needed soonest is asked for last.
        self.show_home();
        if first {
            self.stock_splash();
        } else if let Some(key) = open {
            // The books stand for positions that may have moved.
            self.reopen_shelf(&key);
        }
        self.show_strip();
        self.set_light();
        #[cfg(feature = "dev")]
        if first {
            self.jump();
        }
        if *self.nav.now() != Screen::Splash {
            self.arrive();
        }
    }

    fn pictures_arrived(&mut self) {
        let new = self.pictures.collect();
        if new > 0 {
            self.note(|| format!("{new} pictures"));
        }
        self.show_strip();
        self.refresh();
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

    // ---- the frame counter

    fn note(&mut self, what: impl FnOnce() -> String) {
        if let Some(meter) = &mut self.meter {
            meter.note(what());
        }
    }

    /// A frame is drawn.
    fn measure(&mut self, door: &Door) {
        let Some(meter) = &mut self.meter else { return };
        let moving = door.global::<Motion>().get_running();
        let scene = format!("{:?}", self.stage.now());
        let report = meter.after(Instant::now(), (&scene, moving), moving || !self.playing.is_empty());
        if let Some(text) = report.log {
            log::info!("{text}");
        }
        if let Some(text) = report.screen {
            door.set_meter(text.into());
        }
    }

    // ---- moving between screens

    fn open(&mut self, screen: Screen) {
        self.nav.open(screen);
        self.arrive();
    }

    fn back(&mut self) {
        self.nav.back();
        self.arrive();
    }

    fn go_home(&mut self) {
        self.open(Screen::Home);
    }

    /// The screen to draw. An empty library has Geese instead of a bare Home.
    fn kind(&self) -> Kind {
        match self.nav.now() {
            Screen::Home if self.stock.games.is_empty() => Kind::NoGames,
            Screen::Favorites if self.stock.favorites.len() > walls::MOST_SPINES => Kind::List,
            screen => screen.kind(),
        }
    }

    /// Brings the screen that is now open on stage. The move never holds up a finger: the new screen has the touch at
    /// once.
    fn arrive(&mut self) {
        let kind = self.kind();
        if self.stage.now() == Kind::Shelf && kind != Kind::Shelf && nav::height(kind) < nav::height(Kind::Shelf) {
            self.shelf.leave();
            // The books go on their own, so the screen below shows between them.
            if let Some(door) = self.door() {
                door.set_shelf_passing(true);
            }
        }
        self.stage.go(kind);
        self.note(|| format!("{kind:?} opened"));
        self.show(kind);
        self.place_stage();
        self.choose_clip();
        self.wake();
    }

    fn place_stage(&self) {
        let Some(door) = self.door() else { return };
        let stage = door.global::<crate::Stage>();
        stage.set_now(self.stage.now());
        stage.set_other(self.stage.other().unwrap_or(Kind::None));
        stage.set_upper(self.stage.upper());
        stage.set_away(self.stage.away());
    }

    fn on_stage(&self, kind: Kind) -> bool {
        self.stage.now() == kind || self.stage.other() == Some(kind)
    }

    /// Fills the screens being drawn with what is known now.
    fn refresh(&mut self) {
        for kind in [Some(self.stage.now()), self.stage.other()].into_iter().flatten() {
            self.show(kind);
        }
    }

    fn show(&mut self, kind: Kind) {
        match kind {
            Kind::None | Kind::Splash | Kind::NoGames => {}
            Kind::Home => self.show_home(),
            Kind::Setup => self.show_setup(),
            Kind::System => self.show_system(),
            Kind::List => self.show_list(),
            Kind::Wall => self.show_wall(),
            Kind::Favorites => self.show_favorites(),
            Kind::Shelf => self.redraw_shelf(),
            Kind::Page => self.show_page(),
            Kind::Replace => self.show_replace(),
            Kind::Cabinet | Kind::Cancel => self.show_cabinet(),
            Kind::Settings => self.show_settings(),
            Kind::ShutDown => self.show_shut_down(),
            Kind::Pick => self.show_pick(),
            Kind::Address | Kind::Name => self.show_keys(),
            Kind::Idle => self.show_idle(),
        }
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
        moving |= self.home_frame(time);
        moving |= self.shelf_frame(time);
        moving |= self.list_frame(time);
        moving |= self.wall_frame(time);
        moving |= self.page_frame(time);
        moving |= self.loading_frame(time);
        if self.stage.moving() && !self.moves_itself() {
            self.stage.frame(time);
            self.place_stage();
            moving = true;
        }
        self.choose_clip();
        if let Some(door) = self.door()
            && !moving
        {
            door.global::<Motion>().set_running(false);
        }
        if let Some(meter) = &mut self.meter {
            meter.worked(now.elapsed());
        }
    }

    /// Home over the splash, and the shelf's books, come and go by their own rules.
    fn moves_itself(&self) -> bool {
        match self.stage.upper() {
            Kind::Shelf => self.shelf.is_flying(),
            Kind::Home => self.home.is_arriving(),
            _ => false,
        }
    }

    // ---- the one clip

    /// Puts the newest video frame on screen. True if there was one.
    fn show_clip_frame(&mut self) -> bool {
        let Some((clip, image)) = self.player.as_mut().and_then(video::Player::take) else { return false };
        let game = self.playing.iter().find(|p| p.clip.path == clip).map(|p| p.game);
        let (Some(door), Some(game)) = (self.door(), game) else { return false };
        let shown = door.global::<Clip>();
        shown.set_frame(image);
        start::reached_once(&self.clip_seen, "the first clip plays");
        if shown.get_game() != game as i32 {
            self.note(|| "a clip began".into());
            shown.set_game(game as i32);
            match self.stage.now() {
                Kind::Home => self.reel_to(game),
                Kind::System => self.system_to(game),
                Kind::Idle => self.idle_to(game),
                _ => {}
            }
        }
        true
    }

    /// What this screen plays, or `None` while it is still moving, so nothing starts mid-swipe.
    fn reel(&self) -> Option<Reel> {
        let nothing = Some(Reel { games: Vec::new(), at: 0, width: 1, height: 1 });
        if self.rest.is_dark() {
            return nothing;
        }
        if self.stage.moving() && !matches!(self.stage.now(), Kind::Cancel | Kind::Cabinet | Kind::Shelf) {
            return None;
        }
        match self.stage.now() {
            Kind::Home => self.home_reel(),
            Kind::System => self.system_reel(),
            Kind::Shelf => self.shelf_reel(),
            Kind::Page => self.page_game().map(|n| Reel::one(n, 800, 600)),
            Kind::Favorites if self.stock.favorites.len() == 1 => Some(Reel::one(self.stock.favorites[0], 800, 600)),
            Kind::Cabinet | Kind::Cancel => self.cabinet_reel(),
            Kind::Idle => self.idle_reel(),
            _ => nothing,
        }
    }

    /// Gives the player what the screen now wants.
    fn choose_clip(&mut self) {
        let Some(reel) = self.reel() else { return };
        let clip = |&n: &usize| {
            let clip = self.stock.game(n)?.clip.as_ref()?;
            Some(Playing { clip: video::Clip { path: clip.path.clone(), start: clip.start, end: clip.end }, game: n })
        };
        let first = reel.at.min(reel.games.len());
        let clips: Vec<Playing> = reel.games[first..].iter().chain(&reel.games[..first]).filter_map(clip).collect();
        let same = clips.len() == self.playing.len() && clips.iter().all(|c| self.playing.contains(c));
        let Some(player) = self.player.as_ref().filter(|_| !same) else { return };
        if clips.is_empty() {
            player.stop();
        } else {
            let paths = clips.iter().map(|c| c.clip.clone()).collect();
            player.play(video::Playlist { clips: paths, width: reel.width, height: reel.height });
        }
        self.note(|| "a clip was asked for".into());
        self.playing = clips;
    }

    // ---- what every screen needs

    fn look(&self, n: usize) -> Look {
        let Some(game) = self.stock.game(n) else { return plain_look(String::new()) };
        Look {
            game: n as i32,
            title: game.title.clone().into(),
            field: color(game.colors.field),
            text_color: color(game.colors.text),
            accent: color(game.colors.accent),
            accent_text: color(game.colors.accent_text),
        }
    }

    /// The same for a game the service talks about, which may be gone from the shelf.
    fn look_of(&self, game: &booty_proto::Game) -> Look {
        self.stock.find_sent(game).map_or_else(|| plain_look(game.title.clone()), |n| self.look(n))
    }

    /// The part of a system's painting that still says which system it is, in a small space. An unknown game that does
    /// not say what it is for stands in Craig's arcade.
    fn detail(&self, system: Option<System>, width: u32, height: u32) -> Cut {
        match self.stock.system(system) {
            Some(shelf) => {
                let part = if width * 3 < height * 2 { shelf.foot } else { shelf.square };
                Cut::new(Source::Painting(shelf.system), part, width, height)
            }
            None => Cut::new(Source::Arcade, WHOLE, width, height),
        }
    }

    fn painting(system: Option<System>, width: u32, height: u32) -> Cut {
        Cut::new(system.map_or(Source::Arcade, Source::Painting), WHOLE, width, height)
    }

    /// What stands where a game's clip will play: the very frame it starts with, so nothing jumps when it does.
    fn first_frame(&mut self, n: usize, width: u32, height: u32) -> slint::Image {
        let clip = self.stock.game(n).and_then(|g| g.clip.as_ref());
        let Some((clip, poster)) = clip.and_then(|c| Some((c, c.poster.as_ref()?))) else {
            return self.still(n, width, height);
        };
        // Games made for a tall or a wide screen keep their shape.
        let by =
            (f64::from(width) / f64::from(clip.width.max(1))).min(f64::from(height) / f64::from(clip.height.max(1)));
        let size = |side: u32| ((f64::from(side) * by).round() as u32).max(1);
        let poster = Cut::whole(poster, size(clip.width), size(clip.height));
        let bare = Self::painting(self.stock.game(n).and_then(|g| g.system), width, height);
        self.pictures.get_or(Some(poster), bare).unwrap_or_default()
    }

    /// The game being played, filling a space of any shape. Its clip's first frame is always that; a picture may be
    /// its title.
    fn gameplay(&mut self, n: usize, width: u32, height: u32) -> slint::Image {
        let poster = self.stock.game(n).and_then(|g| g.clip.as_ref()?.poster.as_ref());
        match poster.map(|poster| Cut::whole(poster, width, height)) {
            Some(cut) => self.pictures.get(&cut).unwrap_or_default(),
            None => self.still(n, width, height),
        }
    }

    /// A picture of the game being played. A game with none shows its whole system.
    fn still(&mut self, n: usize, width: u32, height: u32) -> slint::Image {
        let Some(page) = self.stock.games.get(n) else {
            return self.pictures.get(&Self::painting(None, width, height)).unwrap_or_default();
        };
        let picture = stock::still(page).map(|image| Cut::whole(image, width, height));
        let bare = Self::painting(page.game.system, width, height);
        self.pictures.get_or(picture, bare).unwrap_or_default()
    }

    /// A game's poster art: its cover, or else its flyer, or else a picture of it being played.
    fn poster(&mut self, n: usize, width: u32, height: u32) -> slint::Image {
        let art = self.stock.games.get(n).and_then(|page| {
            let cover = page.game.cover.as_ref().map(|c| Cut::whole(&c.image, width, height));
            cover.or_else(|| page.flyer.as_ref().map(|f| Cut::whole(f, width, height)))
        });
        match art {
            Some(art) => {
                let spare = Self::painting(self.stock.game(n).and_then(|g| g.system), width, height);
                self.pictures.get_or(Some(art), spare).unwrap_or_default()
            }
            None => self.still(n, width, height),
        }
    }
}

fn plain_look(title: String) -> Look {
    let (dark, white) = (slint::Color::from_rgb_u8(0x3a, 0x36, 0x3a), slint::Color::from_rgb_u8(255, 255, 255));
    let ink = slint::Color::from_rgb_u8(0x14, 0x10, 0x14);
    Look { game: -1, title: title.into(), field: dark, text_color: white, accent: white, accent_text: ink }
}

/// What a second line under a title says: the rest of the title, and which version this is.
fn rest_of_title(page: &GamePage) -> String {
    let (rest, version) = (page.game.rest_of_title.as_str(), page.version.as_deref().unwrap_or_default());
    // Some titles already say which version they are, "(512 MB)" for one.
    let rest = if rest.contains(version) { rest.trim_matches(['(', ')']) } else { rest };
    let version = if rest.contains(version) { "" } else { version };
    [rest, version].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn color(c: booty_library::Color) -> slint::Color {
    slint::Color::from_rgb_u8(c.red, c.green, c.blue)
}

fn darker(c: slint::Color, by: f32) -> slint::Color {
    toward(c, 0.0, by)
}

/// A step away from a block's words: darker under light ones, lighter under dark ones.
fn step_away(fill: slint::Color, words: slint::Color, by: f32) -> slint::Color {
    toward(fill, if words.green() > 128 { 0.0 } else { 255.0 }, by)
}

fn toward(c: slint::Color, end: f32, by: f32) -> slint::Color {
    let part = |v: u8| (f32::from(v) + (end - f32::from(v)) * by).round() as u8;
    slint::Color::from_rgb_u8(part(c.red()), part(c.green()), part(c.blue()))
}

/// The systems' names are the makers' own, the same in every language.
fn system_name(system: System) -> &'static str {
    match system {
        System::Naomi => "NAOMI",
        System::Naomi2 => "NAOMI 2",
        System::Atomiswave => "Atomiswave",
        System::Triforce => "Triforce",
        System::Chihiro => "Chihiro",
    }
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}

fn lines(items: Vec<String>) -> ModelRc<SharedString> {
    model(items.into_iter().map(SharedString::from).collect())
}

/// Changes only what is different, so what stays the same is not laid out again.
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: Vec<T>) {
    if model.row_count() != items.len() {
        return model.set_vec(items);
    }
    for (n, item) in items.into_iter().enumerate() {
        if model.row_data(n).as_ref() != Some(&item) {
            model.set_row_data(n, item);
        }
    }
}

/// The same for a list the screen already has. `set` is only for the first time.
fn put<T: Clone + PartialEq + 'static>(now: &ModelRc<T>, items: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    match now.as_any().downcast_ref::<VecModel<T>>() {
        Some(kept) => update(kept, items),
        None => set(model(items)),
    }
}

fn any_below(limit: usize) -> usize {
    use std::hash::{BuildHasher, RandomState};
    // Each RandomState is seeded by the system, which is all the chance a slot machine needs.
    (RandomState::new().hash_one(limit) % limit.max(1) as u64) as usize
}
