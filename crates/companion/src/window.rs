//! Shows the flow on the screen, and brings it what the person does. Everything here is on the drawing thread.

use crate::{
    clip::{Clip, Wanted},
    desk::{Desk, World},
    flow::{Failure, Flow, News, Notice, Order, Over, Renewal, Report, Scene, Work},
    opening,
    pace::minutes_and_seconds,
    places,
    row::Row,
    screens::*,
    sound::{Sound, Sounds},
};
use booty_cardmaker::{Drive, Stage};
use booty_library::{Crop, System};
use booty_outfit::{CardGame, GameKey, size};
use booty_ui::{
    ink,
    motion::{Clock, Feel, Spring},
    pictures::{Cut, Pictures, Source, WHOLE},
};
use slint::{
    ComponentHandle, Model, ModelRc, SharedString, VecModel,
    winit_030::{
        CustomApplicationHandler, EventResult, WinitWindowAccessor,
        winit::{event::WindowEvent, event_loop::ActiveEventLoop, window::ResizeDirection},
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

const SLIDE: Feel = Feel { speed: 21.0, damping: 1.0 };
/// `Theme.ink`.
/// How long the news of a new SD card stays: as long as its music.
const CHEER: Duration = Duration::from_millis(4300);
/// From the landing of a game to the news that all are there.
const LANDING: Duration = Duration::from_millis(500);
const CHEER_GAMES: Duration = Duration::from_millis(3200);
const INK: slint::Color = slint::Color::from_rgb_u8(0x14, 0x10, 0x14);
/// The window is without the system's title bar, and has what that did in it.
const OWN_FRAME: bool = !cfg!(target_os = "macos");
const PAINTINGS: [System; 5] = [System::Naomi, System::Chihiro, System::Atomiswave, System::Triforce, System::Naomi2];
/// Files dropped together arrive one by one. After this long there are no more.
const TOGETHER: Duration = Duration::from_millis(60);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `what` on the app. Slint can call back in the middle of a call; that one waits its turn.
pub fn with_app(what: impl FnOnce(&mut App) + 'static) {
    APP.with(|app| match app.try_borrow_mut() {
        Ok(mut app) => {
            if let Some(app) = app.as_mut() {
                what(app);
            }
        }
        Err(_) => slint::Timer::single_shot(Duration::ZERO, move || with_app(what)),
    });
}

/// A picture of a game on the shelf, and the file it was made from.
type Shown = (PathBuf, slint::Image);

pub struct App {
    pub window: Companion,
    pub flow: Flow,
    desk: Desk,
    row: Row,
    clip: Clip,
    /// The last picture of each clip that can still be seen.
    frames: HashMap<GameKey, slint::Image>,
    clips: Rc<VecModel<ClipFace>>,
    /// The window cannot be seen, so nothing plays.
    hidden: bool,
    /// Pictures shown since it was last checked whether the window can be seen.
    shown: u32,
    faces: Rc<VecModel<SpineFace>>,
    places: Rc<VecModel<SpinePlace>>,
    drives: Rc<VecModel<DriveFace>>,
    left_out: Rc<VecModel<LeftFile>>,
    pictures: Pictures,
    feet: HashMap<GameKey, Shown>,
    stills: HashMap<GameKey, Shown>,
    /// The same, small and of every game: what an opened one shows until its own is there.
    glimpses: HashMap<GameKey, Shown>,
    /// What is on the shelf now, to know a new game from one that was there.
    keys: Vec<GameKey>,
    ink: Rc<ink::Ink>,
    away: Spring,
    clock: Clock,
    cheering: slint::Timer,
    /// Copied games that are not in their places yet.
    held: Vec<GameKey>,
    /// Games that are being removed, for as long as any of them can be seen.
    falling: Vec<CardGame>,
    landed: Option<Instant>,
    began: Instant,
    frame: Instant,
    hovering: usize,
    dropped: Vec<PathBuf>,
    /// This app can replace itself with a newer one.
    renews: bool,
    sounds: Sounds,
    /// What there was to hear about, to know when it is something new.
    heard: (Scene, Option<Notice>),
}

/// Slint makes the window right after this, and only from here on is it known what screens there are.
struct Opening;

impl CustomApplicationHandler for Opening {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) -> EventResult {
        if let Some((size, position)) = opening::opening(event_loop) {
            with_app(move |app| {
                app.window.set_opens_width(size.width);
                app.window.set_opens_height(size.height);
                if let Some(position) = position {
                    app.window.window().set_position(position);
                }
            });
        }
        EventResult::Propagate
    }
}

pub fn run(world: World) -> anyhow::Result<()> {
    let backend = slint::BackendSelector::new().with_winit_custom_application_handler(Opening);
    // Through X11 on Wayland desktops too: Wayland gives winit no dropped files yet. Without this Slint goes for Wayland.
    #[cfg(target_os = "linux")]
    let backend = if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        let mut events = slint::winit_030::winit::event_loop::EventLoop::with_user_event();
        slint::winit_030::winit::platform::x11::EventLoopBuilderExtX11::with_x11(&mut events);
        backend.with_winit_event_loop_builder(events)
    } else {
        backend
    };
    backend.select()?;
    // The desktop finds the name and the icon in booty.desktop by this.
    #[cfg(target_os = "linux")]
    slint::set_xdg_app_id("booty")?;
    let window = Companion::new()?;
    window.global::<Frame>().set_own(OWN_FRAME);
    let app = App::new(window.clone_strong(), world)?;
    APP.with(|slot| *slot.borrow_mut() = Some(app));
    connect(&window);
    with_app(App::show);
    window.run()?;
    // The desk and its threads go before the window's own things do.
    APP.with(|slot| slot.borrow_mut().take());
    Ok(())
}

impl App {
    fn new(window: Companion, world: World) -> anyhow::Result<Self> {
        let arrived = || {
            let _ = slint::invoke_from_event_loop(|| with_app(App::pictures_arrived));
        };
        let ink = Rc::new(ink::Ink::default());
        crate::connect_lettering(ink.clone(), &window.global::<Ink>());
        let known = ink.clone();
        window.global::<Ink>().on_wrap(move |text, width, size| {
            let lines = sentence(&known, &text, width, size).into_iter().map(SharedString::from);
            ModelRc::new(lines.collect::<VecModel<_>>())
        });
        let flow = Flow::new(world.newest.is_some(), world.site.can_download());
        let world_renews = world.renew.is_some();
        let desk = Desk::new(world, |round, news| {
            // The loop is gone only when the app is closing.
            let _ = slint::invoke_from_event_loop(move || with_app(move |app| app.news(round, news)));
        });
        let now = Instant::now();
        let app = Self {
            flow,
            desk,
            row: Row::default(),
            clip: Clip::default(),
            frames: HashMap::new(),
            clips: Rc::default(),
            hidden: false,
            shown: 0,
            faces: Rc::default(),
            places: Rc::default(),
            drives: Rc::default(),
            left_out: Rc::default(),
            pictures: Pictures::new(arrived)?,
            feet: HashMap::new(),
            stills: HashMap::new(),
            glimpses: HashMap::new(),
            keys: Vec::new(),
            ink,
            away: Spring::resting(0.0),
            clock: Clock::default(),
            cheering: slint::Timer::default(),
            held: Vec::new(),
            falling: Vec::new(),
            landed: None,
            began: now,
            frame: now,
            hovering: 0,
            dropped: Vec::new(),
            renews: world_renews,
            sounds: Sounds::new(places::kept().join("sounds off")),
            heard: (Scene::PutIn, None),
            window,
        };
        let shelf = app.window.global::<ShelfView>();
        shelf.set_faces(app.faces.clone().into());
        shelf.set_places(app.places.clone().into());
        shelf.set_clips(app.clips.clone().into());
        app.window.global::<PickView>().set_drives(app.drives.clone().into());
        app.window.global::<LeftOutView>().set_files(app.left_out.clone().into());
        app.window.global::<SettingsView>().set_version(env!("CARGO_PKG_VERSION").into());
        Ok(app)
    }

    fn news(&mut self, round: u64, news: News) {
        if self.desk.is_now(round) {
            let orders = self.flow.news(news, self.began.elapsed());
            self.follow(orders);
        }
    }

    /// Hands the flow's orders on, and shows where it is now.
    pub fn follow(&mut self, orders: Vec<Order>) {
        for order in orders {
            if matches!(order, Order::Eject(_) | Order::Remove(_)) {
                let leaving = self.clip.let_go();
                self.desk.wait_for(leaving);
            }
            if order == Order::Quit {
                let _ = slint::quit_event_loop();
            } else {
                self.desk.take(order);
            }
        }
        self.show();
    }

    pub fn sign_in(&mut self, name: String, password: String) {
        self.flow.asking();
        self.desk.sign_in(name, password);
        self.show();
    }

    #[cfg(feature = "dev")]
    pub fn know(&self, name: &str) {
        self.desk.know(name);
    }

    // ---- the screens

    pub fn show(&mut self) {
        self.turn_to(match (&self.flow.over, &self.flow.scene) {
            (Some(Over::LeftOut), _) => Kind::LeftOut,
            (Some(Over::SignIn { .. }), _) => Kind::SignIn,
            (Some(Over::Settings), _) => Kind::Settings,
            // The last step of making it: that screen stays.
            (None, Scene::Making { .. } | Scene::Opening { made: true, .. }) => Kind::Making,
            (None, Scene::PutIn | Scene::Opening { .. } | Scene::Pulled | Scene::Ejecting | Scene::SendOff { .. }) => {
                Kind::Slot
            }
            (None, Scene::Pick) => Kind::Pick,
            (None, Scene::Erase(_) | Scene::Failed { .. }) => Kind::Ask,
            (None, Scene::Shelf) => Kind::Shelf,
        });
        self.show_slot();
        self.show_pick();
        self.show_ask();
        self.show_making();
        self.show_shelf();
        self.window.global::<Room>().set_news(self.flow.new_app().is_some());
        self.show_over();
        self.follow_clip();
        self.tell_the_ear();
    }

    /// The bar at the bottom is green for a while: these games are added, or with none, the SD card is new.
    fn cheer(&self, added: usize, time: Duration) {
        let view = self.window.global::<ShelfView>();
        view.set_added(added as i32);
        view.set_fresh(true);
        let end = || with_app(|app| app.window.global::<ShelfView>().set_fresh(false));
        self.cheering.start(slint::TimerMode::SingleShot, time, end);
    }

    fn tell_the_ear(&mut self) {
        // The last one has to land first, and be heard.
        let landing = self.row.flies() || self.landed.is_some_and(|then| then.elapsed() < LANDING);
        if !landing && let Some(added) = self.flow.take_added() {
            self.sounds.play(Sound::AllAdded);
            self.cheer(added, CHEER_GAMES);
        }
        let notice = self.flow.card.as_ref().and_then(|card| card.notice.clone());
        let now = (self.flow.scene.clone(), notice);
        if now != self.heard {
            let before = std::mem::replace(&mut self.heard, now);
            if let Some(sound) = sound_of(&before, &self.heard) {
                self.sounds.play(sound);
                if sound == Sound::SetupDone {
                    self.cheer(0, CHEER);
                }
            }
        }
    }

    /// Slides to another screen. Halfway through one slide the next begins from there.
    fn turn_to(&mut self, kind: Kind) {
        let now = self.window.get_now();
        if kind == now {
            return;
        }
        let depth = |kind: Kind| match kind {
            Kind::Slot => 0,
            Kind::Pick => 1,
            Kind::Ask => 2,
            Kind::Making => 3,
            Kind::Shelf => 4,
            Kind::LeftOut | Kind::SignIn | Kind::Settings => 5,
        };
        // Back to the slot after the send-off is not a step back: something else begins.
        self.window.set_back(depth(kind) < depth(now) && kind != Kind::Slot);
        self.window.set_other(now);
        self.window.set_away(1.0);
        self.window.set_now(kind);
        self.away = Spring { at: 1.0, velocity: 0.0, target: 0.0 };
        self.move_on();
    }

    fn show_slot(&self) {
        let view = self.window.global::<SlotView>();
        let flow = &self.flow;
        let scene = match flow.scene {
            Scene::PutIn | Scene::Opening { made: false, .. } => SlotScene::PutIn,
            Scene::Pulled => SlotScene::PutBack,
            Scene::Ejecting => SlotScene::Ejecting,
            Scene::SendOff { .. } => SlotScene::Done,
            // Sliding out: it stays what it was.
            _ => return,
        };
        view.set_scene(scene);
        view.set_inside(matches!(flow.scene, Scene::Opening { .. } | Scene::Ejecting));
        view.set_waiting(flow.waiting() as i32);
        if let Scene::SendOff { games } = flow.scene {
            view.set_games(games as i32);
        }
        if let Some(card) = &flow.card {
            view.set_name(called(&card.drive).into());
        }
    }

    fn show_pick(&mut self) {
        if matches!(self.flow.scene, Scene::PutIn | Scene::Pick) {
            ready_paintings(&mut self.pictures);
        }
        if self.flow.scene != Scene::Pick {
            return;
        }
        let faces = self.flow.choices().into_iter().map(|drive| {
            let (number, unit) = label_size(drive.id.size);
            let name = called(drive);
            let (top, rest) = halves(name);
            let names: Vec<&str> = drive.volumes.iter().map(|v| v.name.as_str()).filter(|n| !n.is_empty()).collect();
            DriveFace {
                name: capitals(name),
                top: capitals(top),
                rest: capitals(rest),
                number: number.into(),
                unit: unit.into(),
                holds: names.join(", ").into(),
                booty: drive.is_booty(),
            }
        });
        update(&self.drives, faces.collect());
    }

    fn show_ask(&mut self) {
        let view = self.window.global::<AskView>();
        let (drive, question, why) = match &self.flow.scene {
            Scene::Erase(drive) => {
                ready_paintings(&mut self.pictures);
                (drive, Question::Erase, "")
            }
            Scene::Failed { drive, failure, why, .. } => {
                let question = match failure {
                    Failure::BadCard => Question::BadCard,
                    Failure::Unfinished => Question::Stopped,
                    Failure::Offline => Question::Offline,
                    Failure::Permission => Question::Permission,
                    Failure::NoImage => Question::NoImage,
                    Failure::OldApp => Question::OldApp,
                    Failure::NotBooty => Question::NotBooty,
                    Failure::Other => Question::Other,
                };
                (drive, question, why.as_str())
            }
            _ => return,
        };
        let (number, unit) = label_size(drive.id.size);
        view.set_question(question);
        view.set_why(why.into());
        view.set_name(strings(self.ink.name_lines(&capitals(called(drive))).into_iter().take(2)));
        view.set_number(number.into());
        view.set_unit(unit.into());
        view.set_booty(drive.is_booty());
        view.set_games(self.flow.card.as_ref().map_or(-1, |card| card.shelf.games.len() as i32));
    }

    fn show_making(&mut self) {
        let Scene::Making { drive, update, progress, left, stopping } = &self.flow.scene else { return };
        let view = self.window.global::<MakingView>();
        view.set_doing(match progress.map(|p| p.stage) {
            _ if *update => Doing::Updating,
            None | Some(Stage::Downloading) => Doing::Getting,
            Some(Stage::CheckingFile) => Doing::CheckingFile,
            Some(Stage::Asking) => Doing::Asking,
            Some(Stage::Writing) => Doing::Writing,
            Some(Stage::CheckingCard) => Doing::Checking,
            Some(Stage::Opening) => Doing::Opening,
        });
        view.set_share(progress.filter(|p| p.total > 0).map_or(-1.0, |p| p.share()));
        let (minutes, seconds) = minutes_and_seconds(*left);
        view.set_minutes(minutes);
        view.set_seconds(seconds);
        view.set_stopping(*stopping);
        let (number, unit) = label_size(drive.id.size);
        view.set_name(called(drive).into());
        view.set_number(number.into());
        view.set_unit(unit.into());
        if view.get_paintings().row_count() == 0 {
            view.set_first(self.pictures.get(&painting(PAINTINGS[0])).unwrap_or_default());
            let pictures: Vec<slint::Image> =
                PAINTINGS.iter().filter_map(|system| self.pictures.get(&painting(*system))).collect();
            if pictures.len() == PAINTINGS.len() {
                view.set_paintings(ModelRc::new(VecModel::from(pictures)));
            }
        }
    }

    fn show_over(&mut self) {
        // Asked for all along, so that they are there before the screen comes in.
        let arcade = |pictures: &mut Pictures, part: Crop, width, height| {
            pictures.get(&Cut::new(Source::Arcade, part, width, height)).unwrap_or_default()
        };
        let beside = arcade(&mut self.pictures, Crop { right: 0.395, ..WHOLE }, 960, 1520);
        self.window.global::<SignInView>().set_arcade(beside);
        let above = arcade(&mut self.pictures, Crop { top: 0.09, bottom: 0.79, ..WHOLE }, 2208, 966);
        self.window.global::<SettingsView>().set_arcade(above);
        match &self.flow.over {
            Some(Over::LeftOut) => {
                let files = self.flow.card.iter().flat_map(|c| &c.refused);
                let files =
                    files.map(|file| LeftFile { name: file.from.as_str().into(), why: file.why.to_string().into() });
                update(&self.left_out, files.collect());
            }
            Some(Over::SignIn { trouble, asking }) => {
                let view = self.window.global::<SignInView>();
                view.set_trouble(trouble.as_str().into());
                view.set_asking(*asking);
            }
            Some(Over::Settings) => {
                let view = self.window.global::<SettingsView>();
                view.set_signed_in(matches!(self.flow.login, Some(Some(_))));
                view.set_has_card(self.flow.can_start_over());
                view.set_sounds(self.sounds.on());
                view.set_report(match self.flow.report {
                    Report::Resting => ReportStage::Resting,
                    Report::Saving => ReportStage::Saving,
                    Report::Saved => ReportStage::Saved,
                    Report::Failed => ReportStage::Failed,
                });
                self.show_updates(&view);
            }
            None => {}
        }
    }

    /// What is newer than what is here, and how far replacing it is.
    fn show_updates(&self, view: &SettingsView) {
        let card = self.flow.card.as_ref();
        let version = card.map_or(self.flow.new_booty(), |card| card.version.as_deref());
        view.set_booty_version(version.unwrap_or_default().into());
        view.set_card_in(card.is_some());
        view.set_new_app(self.flow.new_app().unwrap_or_default().into());
        view.set_in_place(self.renews && self.flow.can_fetch_app());
        let (stage, share, why) = match &self.flow.renewal {
            Renewal::Resting => (AppStage::Resting, 0.0, ""),
            Renewal::Fetching(share) => (AppStage::Fetching, *share, ""),
            Renewal::Fetched(_) | Renewal::Replacing | Renewal::Replaced => (AppStage::Waiting, 1.0, ""),
            Renewal::Failed(why) => (AppStage::Failed, 0.0, why.as_str()),
        };
        view.set_app_stage(stage);
        view.set_app_share(share);
        view.set_app_trouble(why.into());
        let booty = self.flow.new_booty().filter(|_| self.flow.can_update() && self.flow.can_start_over());
        view.set_new_booty(booty.unwrap_or_default().into());
    }

    // ---- the shelf

    fn show_shelf(&mut self) {
        let Some(card) = self.flow.card.as_ref().filter(|_| self.flow.scene == Scene::Shelf) else {
            // Nobody sees them fall any more.
            self.falling.clear();
            return;
        };
        let view = self.window.global::<ShelfView>();
        view.set_games(card.shelf.games.len() as i32);
        view.set_name(capitals(called(&card.drive)));
        let (number, unit) = label_size(card.drive.id.size);
        view.set_size(format!("{number} {unit}").into());
        if let Some(space) = card.space {
            view.set_free(size(space.free).into());
            view.set_used(used(space.free, card.drive.id.size));
        }
        view.set_newer(self.flow.can_update());
        view.set_old_app(self.flow.needs_new_app());
        if self.flow.can_update() {
            ready_paintings(&mut self.pictures);
        }
        view.set_stopping(card.stopping);
        view.set_left_out(card.refused.len() as i32);
        view.set_can_remove(self.flow.can_remove());
        // Going away, the question keeps its words until it is gone.
        view.set_asks(!card.picked.is_empty());
        if let Some(first) = card.shelf.games.iter().find(|game| card.picked.contains(&game.key)) {
            view.set_picked(card.picked.len() as i32);
            view.set_picked_name(capitals(&first.look.main_title));
            view.set_picked_rest(first.look.rest_of_title.as_str().into());
            view.set_picked_size(size(self.flow.picked_bytes()).into());
        }
        let mut got = -1.0;
        match &card.work {
            // The art has to stop first, but the answer is seen at once.
            _ if !card.going.is_empty() => {
                let (title, done, of) = match &card.work {
                    Work::Removing { title, done, of } => (title.as_str(), *done, *of),
                    _ => ("", 0, card.going.len()),
                };
                view.set_band(Band::Removing);
                view.set_title(title.into());
                view.set_done(done as i32);
                view.set_of(of as i32);
                view.set_share(share(done as u64, of as u64));
            }
            Work::Resting | Work::Removing { .. } => view.set_band(Band::Resting),
            Work::Looking { done, of } => {
                view.set_band(Band::Looking);
                view.set_title(SharedString::new());
                view.set_done(*done as i32);
                view.set_of(*of as i32);
                view.set_share(share(*done as u64, *of as u64));
            }
            Work::Copying { title, done, of, written, total, left } => {
                view.set_band(Band::Copying);
                view.set_title(title.as_str().into());
                view.set_share(share(*written, *total));
                let (minutes, seconds) = minutes_and_seconds(*left);
                view.set_minutes(minutes);
                view.set_seconds(seconds);
                got = this_file(*done, *of, *written, *total);
            }
            Work::Art { title, bytes, total, left } => {
                view.set_band(Band::Art);
                view.set_title(title.as_str().into());
                view.set_share(share(*bytes, *total));
                let (minutes, seconds) = minutes_and_seconds(*left);
                view.set_minutes(minutes);
                view.set_seconds(seconds);
            }
        }
        let (notice, count, text) = match &card.notice {
            None => (crate::screens::Notice::None, 0, ""),
            Some(Notice::SignIn) => (crate::screens::Notice::SignIn, 0, ""),
            Some(Notice::Tomorrow { games }) => (crate::screens::Notice::Tomorrow, *games, ""),
            Some(Notice::Offline) => (crate::screens::Notice::Offline, 0, ""),
            Some(Notice::Full { games }) => (crate::screens::Notice::Full, *games, ""),
            Some(Notice::NoArt) => (crate::screens::Notice::NoArt, 0, ""),
            Some(Notice::Other(text)) => (crate::screens::Notice::Other, 0, text.as_str()),
        };
        view.set_notice(notice);
        // Going away, a notice keeps its words until it is gone.
        if card.notice.is_some() {
            view.set_notice_count(count as i32);
            view.set_notice_text(text.into());
        }

        // The games on their way are the last spines, under the names they are known by so far.
        let coming: Vec<String> = self.flow.coming().into_iter().map(str::to_owned).collect();
        let mut games = card.shelf.games.clone();
        // Those that are removed are seen until they have fallen out. One that would not go is still there.
        for game in games.iter().filter(|game| card.going.contains(&game.key)) {
            if !self.falling.iter().any(|falls| falls.key == game.key) {
                self.falling.push(game.clone());
            }
        }
        self.falling.retain(|game| {
            card.going.contains(&game.key)
                || !games.iter().any(|there| there.key == game.key) && !self.row.has_fallen(&game.key)
        });
        still_seen(&mut games, &self.falling, &self.keys);
        // Those whose art is still coming stand after the others, and so does one that the person looks at just then.
        self.held.retain(|key| {
            card.without_art.contains(key) || self.row.is_open(key) || self.falling.iter().any(|game| game.key == *key)
        });
        let more: Vec<GameKey> = card.without_art.iter().filter(|key| !self.held.contains(key)).cloned().collect();
        self.held.extend(more);
        self.held.retain(|key| games.iter().any(|game| game.key == *key));
        games.sort_by_key(|game| self.held.iter().position(|key| *key == game.key).map_or(0, |n| n + 1));
        let keys: Vec<GameKey> = games.iter().map(|g| g.key.clone()).collect();
        if keys != self.keys || self.held.len() != self.row.held() {
            let new = !matches!(card.work, Work::Looking { .. });
            self.row.set(
                &keys.iter().collect::<Vec<_>>(),
                self.held.len(),
                new && !self.keys.is_empty() || !coming.is_empty(),
            );
            self.keys = keys;
            self.feet.retain(|key, _| self.keys.contains(key));
            self.stills.retain(|key, _| self.keys.contains(key));
            self.glimpses.retain(|key, _| self.keys.contains(key));
        }
        self.row.coming(coming.len());
        self.row.fall(|key| self.falling.iter().any(|game| game.key == *key));
        let marked: Vec<GameKey> =
            card.picked.iter().chain(self.falling.iter().map(|game| &game.key)).cloned().collect();
        let mut faces: Vec<SpineFace> =
            games.iter().map(|game| SpineFace { picked: marked.contains(&game.key), ..self.face(game) }).collect();
        // Where the last one was copied is an empty slot, and it closes.
        faces.push(SpineFace { field: INK, got: -1.0, ..Default::default() });
        // Counted from the end, so that none changes its color when the first is done.
        let spine = |(n, name): (usize, &String)| {
            on_its_way(name, if n == 0 { got.max(0.0) } else { 0.0 }, (coming.len() - n).is_multiple_of(2))
        };
        faces.extend(coming.iter().enumerate().map(spine));
        self.place();
        update(&self.faces, faces);
        self.move_on();
    }

    fn face(&mut self, game: &CardGame) -> SpineFace {
        let look = &game.look;
        let color = |c: booty_library::Color| slint::Color::from_rgb_u8(c.red, c.green, c.blue);
        let foot = look.foot.as_ref().map(|p| (p.image.path.clone(), Cut::of(p, 164, 340)));
        let foot = Self::picture(&mut self.pictures, &mut self.feet, &game.key, foot);
        // The first picture of its video, so that this starts without a cut. Only of the open game: they are large.
        let is_open = self.row.open().and_then(|n| self.keys.get(n)) == Some(&game.key);
        let still = look.clip.as_ref().and_then(|c| c.poster.as_ref()).or(look.still.as_ref());
        // The feet are seen first, so they are loaded first.
        let glimpse = still
            .filter(|_| look.foot.is_none() || foot.is_some())
            .map(|image| (image.path.clone(), Cut::whole(image, 320, 240)));
        let glimpse = Self::picture(&mut self.pictures, &mut self.glimpses, &game.key, glimpse);
        let still = still.filter(|_| is_open || self.stills.contains_key(&game.key));
        let still = still.map(|image| (image.path.clone(), Cut::whole(image, 960, 720)));
        let still = Self::picture(&mut self.pictures, &mut self.stills, &game.key, still).or(glimpse);
        let year = look.year.map(|year| year.to_string());
        let facts: Vec<String> = look.developer.clone().into_iter().chain(year).collect();
        SpineFace {
            main: capitals(&look.main_title),
            rest: capitals(&look.rest_of_title),
            facts: facts.join(", ").into(),
            system: game.system.map(name_of).unwrap_or_default().into(),
            known: game.known,
            damaged: game.damaged,
            size: size(game.bytes).into(),
            picked: false,
            field: color(look.colors.field),
            text_color: color(look.colors.text),
            has_foot: foot.is_some(),
            foot: foot.unwrap_or_default(),
            has_still: still.is_some(),
            still: still.unwrap_or_default(),
            got: -1.0,
        }
    }

    /// The picture if it is there. While a newer one loads, the one before it.
    fn picture(
        pictures: &mut Pictures,
        shown: &mut HashMap<GameKey, Shown>,
        key: &GameKey,
        wanted: Option<(PathBuf, Cut)>,
    ) -> Option<slint::Image> {
        let (path, cut) = wanted?;
        let before = shown.get(key);
        if before.is_none_or(|(from, _)| *from != path)
            && let Some(image) = pictures.get(&cut)
        {
            shown.insert(key.clone(), (path, image));
        }
        shown.get(key).map(|(_, image)| image.clone())
    }

    fn place(&mut self) {
        let (games, coming, room) = self.row.places();
        let places = games.into_iter().chain(coming).map(|p| SpinePlace {
            x: p.x,
            width: p.width,
            exact: p.exact,
            open: p.open,
            flash: p.flash,
            fall: p.fall,
            flies: p.flight.is_some(),
            flight_x: p.flight.map_or(0.0, |f| f.x),
            flight_width: p.flight.map_or(0.0, |f| f.width),
            lift: p.flight.map_or(0.0, |f| f.lift),
        });
        let places: Vec<SpinePlace> = places.collect();
        // A game that closes keeps its last picture for as long as any of it can be seen.
        let keys = || self.keys.iter().zip(&places).filter(|(_, place)| place.open > 0.01).map(|(key, _)| key);
        self.frames.retain(|key, _| keys().any(|seen| seen == key));
        let clips = self.keys.iter().map(|key| {
            let frame = self.frames.get(key).cloned();
            ClipFace { runs: frame.is_some(), frame: frame.unwrap_or_default() }
        });
        update(&self.clips, clips.collect());
        update(&self.places, places);
        let view = self.window.global::<ShelfView>();
        view.set_room_x(room.x);
        view.set_room_width(room.width);
        view.set_full(self.row.full());
        view.set_room_look(ZoneLook {
            exact: room.exact,
            words_room: room.words_for - 2.0 * (room.words_look.inset + room.words_look.thick) - room.words_look.pad,
            words_edge: room.words_look.inset + room.words_look.thick,
            words_for: room.words_for,
            inset: room.look.inset,
            thick: room.look.thick,
            pad: room.look.pad,
            across: room.across,
            down: room.down,
        });
    }

    fn pictures_arrived(&mut self) {
        if self.pictures.collect() > 0 {
            self.show();
        }
    }

    // ---- the gameplay video

    /// Plays the open game's video, if it is on the SD card and can be seen.
    fn follow_clip(&mut self) {
        let seen = !self.hidden && self.flow.scene == Scene::Shelf && self.flow.over.is_none();
        let open = self.row.open().filter(|_| seen).and_then(|n| self.keys.get(n));
        // The video of a game that is being removed must not be open again.
        let card = self.flow.card.as_ref();
        let game = open.filter(|key| card.is_some_and(|card| !card.going.contains(key)));
        let game = game.and_then(|key| card?.shelf.games.iter().find(|game| game.key == *key));
        let wanted = game.and_then(|game| {
            let clip = game.look.clip.as_ref()?;
            Some(Wanted { key: game.key.clone(), path: clip.path.clone(), start: clip.start, end: clip.end })
        });
        self.clip.play(wanted, || {
            let _ = slint::invoke_from_event_loop(|| with_app(App::clip_arrived));
        });
    }

    fn clip_arrived(&mut self) {
        let Some((key, picture)) = self.clip.take() else { return };
        let key = key.clone();
        if let Some(n) = self.keys.iter().position(|k| *k == key).filter(|n| *n < self.clips.row_count()) {
            self.clips.set_row_data(n, ClipFace { frame: picture.clone(), runs: true });
        }
        self.frames.insert(key, picture);
        // Not every system says so when a window is minimized.
        self.shown += 1;
        if self.shown >= 30 {
            self.look_whether_hidden(None);
        }
    }

    fn look_whether_hidden(&mut self, covered: Option<bool>) {
        self.shown = 0;
        let minimized = self.window.window().with_winit_window(|window| window.is_minimized()).flatten();
        let hidden = minimized == Some(true) || covered == Some(true);
        if hidden != self.hidden {
            self.hidden = hidden;
            self.follow_clip();
        }
    }

    // ---- motion

    /// Something moves from here on: draw until it has come to rest.
    fn move_on(&mut self) {
        let motion = self.window.global::<Motion>();
        if !motion.get_running() {
            self.frame = Instant::now();
            motion.set_running(true);
            self.window.global::<ShelfView>().set_moving(true);
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let passed = now - std::mem::replace(&mut self.frame, now);
        for dt in self.clock.steps(passed) {
            self.row.tick(dt);
            self.away.step(dt, SLIDE);
        }
        if self.row.landed() {
            self.sounds.play(Sound::GameAdded);
            self.landed = Some(Instant::now());
            slint::Timer::single_shot(LANDING, || with_app(App::tell_the_ear));
        }
        let away = self.away.settle(0.001);
        if away {
            self.away = Spring::resting(0.0);
        }
        self.window.set_away(self.away.at.max(0.0));
        let still = self.row.settle() && away;
        self.place();
        let going = |key: &GameKey| self.flow.card.as_ref().is_some_and(|card| card.going.contains(key));
        if self.falling.iter().any(|game| !going(&game.key) && self.row.has_fallen(&game.key)) {
            // From here on the shelf closes.
            return self.show_shelf();
        }
        if still {
            self.window.global::<Motion>().set_running(false);
            self.window.global::<ShelfView>().set_moving(false);
            // One of them was open when its art was there.
            let late = |card: &crate::flow::Card| {
                self.held.iter().any(|k| !card.without_art.contains(k) && !self.row.is_open(k))
            };
            if self.flow.card.as_ref().is_some_and(late) {
                self.show_shelf();
            }
        }
    }

    fn on_row(&mut self, what: impl FnOnce(&mut Row)) {
        let before = self.row.open();
        what(&mut self.row);
        if self.row.open() != before {
            if self.row.open().is_some() {
                self.sounds.play(Sound::Move);
            }
            self.show_shelf();
            self.follow_clip();
        }
        self.move_on();
    }

    /// The game at this place, or the open one, is picked to be removed, or let go of again.
    pub fn pick_game(&mut self, place: Option<usize>) {
        let Some(key) = place.or(self.row.open()).and_then(|n| self.keys.get(n)) else { return };
        if self.flow.can_remove() {
            self.sounds.play(Sound::SettingsClick);
            self.flow.pick_game(key);
            self.show();
        }
    }

    // ---- files over the window

    pub fn hover(&mut self, files: usize) {
        self.hovering = files;
        let welcome = files > 0 && self.flow.scene == Scene::Shelf;
        let view = self.window.global::<ShelfView>();
        view.set_dropping(welcome);
        if welcome {
            view.set_dropping_files(files as i32);
            if self.flow.over.is_some() {
                self.flow.close_over();
                self.show();
            }
        }
        self.row.dropping(welcome);
        self.follow_clip();
        self.move_on();
    }

    fn drop_one(&mut self, file: PathBuf) {
        if self.dropped.is_empty() {
            slint::Timer::single_shot(TOGETHER, || {
                with_app(|app| {
                    let files = std::mem::take(&mut app.dropped);
                    app.drop_files(files);
                });
            });
        }
        self.dropped.push(file);
    }

    pub fn drop_files(&mut self, files: Vec<PathBuf>) {
        self.sounds.play(Sound::FilesDropped);
        self.hover(0);
        let orders = self.flow.drop_files(files);
        self.follow(orders);
    }
}

/// What happened by itself. What the person does is heard where they do it.
fn sound_of(before: &(Scene, Option<Notice>), now: &(Scene, Option<Notice>)) -> Option<Sound> {
    match (&before.0, &now.0) {
        (Scene::Opening { made: true, .. }, Scene::Shelf) => Some(Sound::SetupDone),
        (Scene::Opening { .. } | Scene::Making { .. }, Scene::Shelf) => Some(Sound::Ready),
        (Scene::SendOff { .. }, Scene::SendOff { .. }) | (Scene::Pulled, Scene::Pulled) => None,
        (Scene::Failed { .. }, Scene::Failed { .. }) => None,
        (_, Scene::SendOff { .. }) => Some(Sound::Ready),
        // Stopped by the person themselves.
        (_, Scene::Failed { failure: Failure::Unfinished, .. }) => None,
        (_, Scene::Failed { .. } | Scene::Pulled) => Some(Sound::Trouble),
        _ if before.1 == now.1 => None,
        _ => matches!(now.1, Some(Notice::Full { .. } | Notice::Offline | Notice::Other(_))).then_some(Sound::Trouble),
    }
}

fn connect(window: &Companion) {
    window.on_escape(|| act(Flow::escape));
    window.on_open_files(choose_files);
    // The mouse is in use now, so where the keyboard is does not matter.
    let weak = window.as_weak();
    window.global::<Touch>().on_landed(move || {
        if let Some(window) = weak.upgrade() {
            window.global::<Keyboard>().set_used(false);
        }
    });
    window.global::<Motion>().on_frame(|| with_app(App::tick));

    let slot = window.global::<SlotView>();
    slot.on_settings(|| tell(Flow::settings));
    slot.on_leave_out(|| act(Flow::leave_out));
    slot.on_another(|| act(Flow::another));
    let pick = window.global::<PickView>();
    pick.on_settings(|| tell(Flow::settings));
    pick.on_pick(|n| act(move |flow| flow.pick(n as usize)));
    let ask = window.global::<AskView>();
    ask.on_keep(|| act(Flow::keep));
    ask.on_go(|| act(Flow::again));
    window.global::<MakingView>().on_stop(|| act(Flow::stop_making));

    let shelf = window.global::<ShelfView>();
    shelf.on_settings(|| tell(Flow::settings));
    shelf.on_add(choose_files);
    shelf.on_eject(|| act(Flow::eject));
    shelf.on_pick(|n| with_app(move |app| app.pick_game(Some(n as usize))));
    shelf.on_pick_open(|| with_app(|app| app.pick_game(None)));
    shelf.on_keep(|| act(Flow::keep));
    shelf.on_remove(|| act(Flow::remove));
    shelf.on_stop(|| act(Flow::stop));
    shelf.on_update(|| act(Flow::update));
    shelf.on_notice_key(|| act(Flow::notice_key));
    shelf.on_see_left_out(|| tell(Flow::see_left_out));
    shelf.on_pointed(|x| with_app(move |app| app.on_row(|row| row.point(x))));
    shelf.on_left(|| with_app(|app| app.on_row(Row::leave)));
    shelf.on_turned(|by| with_app(move |app| app.on_row(|row| row.turn(by))));
    shelf.on_step(|by| with_app(move |app| app.on_row(|row| row.step(by as isize))));
    shelf.on_sized(|width, height, tall, zone| {
        with_app(move |app| {
            app.row.size(width, height, tall, zone);
            app.place();
            app.move_on();
        });
    });

    window.global::<LeftOutView>().on_close(|| tell(Flow::close_over));
    let sign_in = window.global::<SignInView>();
    sign_in.on_close(|| tell(Flow::close_over));
    sign_in.on_sign_in(|name, password| with_app(move |app| app.sign_in(name.into(), password.into())));
    let settings = window.global::<SettingsView>();
    settings.on_close(|| tell(Flow::close_over));
    settings.on_sign_out(|| act(Flow::sign_out));
    settings.on_start_over(|| act(Flow::start_over));
    settings.on_send_report(|| act(Flow::report));
    settings.on_update_app(|| act(Flow::update_app));
    settings.on_update_booty(|| act(Flow::update));
    settings.on_switch_sounds(|| {
        with_app(|app| {
            app.sounds.switch();
            // Turned on, it says so itself.
            app.sounds.play(Sound::SettingsClick);
            app.show();
        })
    });

    let hear = window.global::<Hear>();
    hear.on_moved(|| with_app(|app| app.sounds.play(Sound::Move)));
    hear.on_near(|cue| {
        let sound = match cue {
            Cue::Set => Sound::SettingsHover,
            Cue::Eject => Sound::EjectHover,
            Cue::Choose | Cue::Back => Sound::Move,
        };
        with_app(move |app| app.sounds.play(sound));
    });
    hear.on_pressed(|cue| {
        let sound = match cue {
            Cue::Choose => Sound::Choose,
            Cue::Back => Sound::Back,
            Cue::Set => Sound::SettingsClick,
            Cue::Eject => Sound::EjectClick,
        };
        with_app(move |app| app.sounds.play(sound));
    });

    let frame = window.global::<Frame>();
    frame.on_close(|| act(Flow::close));
    let weak = window.as_weak();
    frame.on_resize(move |across, down| {
        if let Some(window) = weak.upgrade() {
            resize(&window, across, down);
        }
    });
    window.window().on_close_requested(|| {
        act(Flow::close);
        slint::CloseRequestResponse::KeepWindowShown
    });
    // While the desktop moves or resizes the window it has the mouse, and it keeps the end of the press to itself. Slint
    // waits for that end before it believes that the mouse is gone, so then it is told.
    let taken = Cell::new(false);
    window.window().on_winit_window_event(move |window, event| {
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => taken.set(true),
            WindowEvent::MouseInput { .. } => taken.set(false),
            WindowEvent::CursorLeft { .. } if taken.get() => {
                window.dispatch_event(slint::platform::WindowEvent::PointerExited)
            }
            WindowEvent::Occluded(covered) => {
                let covered = *covered;
                with_app(move |app| app.look_whether_hidden(Some(covered)));
            }
            WindowEvent::Focused(_) => with_app(|app| app.look_whether_hidden(None)),
            WindowEvent::HoveredFile(_) => with_app(|app| app.hover(app.hovering + 1)),
            WindowEvent::HoveredFileCancelled => with_app(|app| app.hover(0)),
            WindowEvent::DroppedFile(file) => {
                let file = file.clone();
                with_app(move |app| app.drop_one(file));
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Breaks a sentence into lines, and leaves no word or two alone on the last one if narrower lines help.
fn sentence(ink: &ink::Ink, text: &str, width: f32, size: f32) -> Vec<String> {
    let lines = ink.wrap(text, width, size);
    let short = |lines: &[String]| {
        lines
            .last()
            .is_some_and(|line| !line.contains(' ') || ink.of(line, ink::Face::Body).width * size < width * 0.35)
    };
    if lines.len() < 2 || !short(&lines) {
        return lines;
    }
    (1..=24)
        .map(|step| ink.wrap(text, width * (1.0 - 0.02 * step as f32), size))
        .find(|narrower| narrower.len() == lines.len() && !short(narrower))
        .unwrap_or(lines)
}

/// Hands the mouse, which is down on an edge, to the desktop.
fn resize(window: &Companion, across: i32, down: i32) {
    let direction = match (across, down) {
        (-1, -1) => ResizeDirection::NorthWest,
        (0, -1) => ResizeDirection::North,
        (1, -1) => ResizeDirection::NorthEast,
        (-1, 0) => ResizeDirection::West,
        (1, 0) => ResizeDirection::East,
        (-1, 1) => ResizeDirection::SouthWest,
        (0, 1) => ResizeDirection::South,
        _ => ResizeDirection::SouthEast,
    };
    if let Some(Err(why)) = window.window().with_winit_window(|w| w.drag_resize_window(direction)) {
        log::warn!("the window cannot be resized: {why}");
    }
    // The desktop has the mouse now, and this press never ends here. Without an end, the edge would take the next one too.
    let window = window.as_weak();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(window) = window.upgrade() {
            window.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
        }
    });
}

fn act(what: impl FnOnce(&mut Flow) -> Vec<Order> + 'static) {
    with_app(move |app| {
        let orders = what(&mut app.flow);
        app.follow(orders);
    });
}

fn tell(what: impl FnOnce(&mut Flow) + 'static) {
    with_app(move |app| {
        what(&mut app.flow);
        app.show();
    });
}

/// Puts games that are still falling out of the shelf back among the others, each where it stood `before`.
fn still_seen(games: &mut Vec<CardGame>, falling: &[CardGame], before: &[GameKey]) {
    for (n, key) in before.iter().enumerate() {
        let gone = games.iter().all(|game| game.key != *key);
        if let Some(game) = falling.iter().find(|game| gone && game.key == *key) {
            let left = before[..n].iter().rev().find_map(|key| games.iter().position(|game| game.key == *key));
            games.insert(left.map_or(0, |left| left + 1), game.clone());
        }
    }
}

/// The system's own window for picking files. The app goes on behind it.
fn choose_files() {
    with_app(|app| {
        if app.flow.scene != Scene::Shelf {
            return;
        }
        let picked = rfd::AsyncFileDialog::new().set_parent(&app.window.window().window_handle()).pick_files();
        let _ = slint::spawn_local(async move {
            if let Some(files) = picked.await {
                let files = files.iter().map(|file| file.path().to_owned()).collect();
                with_app(move |app| app.drop_files(files));
            }
        });
    });
}

/// Changes only the rows that differ, so only they are drawn again.
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, now: Vec<T>) {
    if model.row_count() != now.len() {
        return model.set_vec(now);
    }
    for (n, row) in now.into_iter().enumerate() {
        if model.row_data(n).as_ref() != Some(&row) {
            model.set_row_data(n, row);
        }
    }
}

fn strings(lines: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(lines.map(SharedString::from).collect::<Vec<_>>()))
}

fn capitals(text: &str) -> SharedString {
    text.to_uppercase().into()
}

/// `got`: how much of it is on the SD card. Every other one is `darker`, to tell them apart.
fn on_its_way(name: &str, got: f32, darker: bool) -> SpineFace {
    let (red, green, blue) = if darker { (0x68, 0x16, 0x4E) } else { (0x8A, 0x1D, 0x68) };
    let (main, rest) = name.split_once(": ").unwrap_or((name, ""));
    SpineFace {
        main: capitals(main),
        rest: capitals(rest),
        field: slint::Color::from_rgb_u8(red, green, blue),
        text_color: slint::Color::from_rgb_u8(255, 255, 255),
        got,
        ..Default::default()
    }
}

/// A name on two lines, as even as its words allow.
fn halves(name: &str) -> (&str, &str) {
    let spaces = name.match_indices(' ').map(|(at, _)| at);
    match spaces.min_by_key(|at| at.abs_diff(name.len() / 2)) {
        Some(at) => (&name[..at], &name[at + 1..]),
        None => (name, ""),
    }
}

/// How full the bar is, by the two numbers written on it: the size of the SD card and what is free. So what Booty itself
/// takes counts too.
fn used(free: u64, size: u64) -> f32 {
    share(size.saturating_sub(free), size)
}

fn share(part: u64, whole: u64) -> f32 {
    if whole == 0 { 0.0 } else { (part as f64 / whole as f64).min(1.0) as f32 }
}

/// How far the file being copied is. Only the bytes of all files are known, so with several it is their even share.
fn this_file(done: usize, of: usize, written: u64, total: u64) -> f32 {
    (share(written, total) * of.max(1) as f32 - done as f32).clamp(0.0, 1.0)
}

/// They are among the next things to be seen, the first of them before the others.
fn ready_paintings(pictures: &mut Pictures) {
    // The newest request is served first.
    PAINTINGS.iter().rev().for_each(|system| drop(pictures.get(&painting(*system))));
}

fn painting(system: System) -> Cut {
    // The wall at Chihiro's top left is too light for the white lettering there, so that side is left out.
    let part = if system == System::Chihiro { Crop { left: 0.138, bottom: 0.862, ..WHOLE } } else { WHOLE };
    Cut::new(Source::Painting(system), part, 1350, 900)
}

fn name_of(system: System) -> &'static str {
    match system {
        System::Naomi => "NAOMI",
        System::Naomi2 => "NAOMI 2",
        System::Atomiswave => "Atomiswave",
        System::Triforce => "Triforce",
        System::Chihiro => "Chihiro",
    }
}

/// What an SD card is called. Many tell nothing but a code, such as `USD` or `SL64G`.
fn called(drive: &Drive) -> &str {
    let code = |name: &str| name.len() <= 6 && !name.contains(|c: char| c == ' ' || c.is_lowercase());
    if drive.is_booty() {
        "Booty SD"
    } else if code(&drive.name) {
        "SD card"
    } else {
        &drive.name
    }
}

/// The size printed on an SD card: the next one that is sold, as a drive always holds a little less.
fn label_size(bytes: u64) -> (String, &'static str) {
    let gigabytes = bytes.div_ceil(1_000_000_000).max(1);
    let sold = gigabytes.next_power_of_two();
    let shown = if gigabytes * 100 >= sold * 85 { sold } else { gigabytes };
    if shown >= 1000 { (shown.div_ceil(1024).to_string(), "TB") } else { (shown.to_string(), "GB") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_cardmaker::{DriveId, Volume};

    #[test]
    fn what_happens_by_itself_is_heard_once() {
        let done = Scene::SendOff { games: 3 };
        let full = || Some(Notice::Full { games: 1 });
        let heard = |before: (&Scene, Option<Notice>), now: (&Scene, Option<Notice>)| {
            sound_of(&(before.0.clone(), before.1), &(now.0.clone(), now.1))
        };
        assert_eq!(heard((&Scene::Ejecting, None), (&done, None)), Some(Sound::Ready));
        let id = DriveId { path: "/dev/x".into(), size: 1, model: String::new(), serial: String::new(), insertion: 0 };
        let opening =
            |made| Scene::Opening { drive: Drive { id: id.clone(), name: String::new(), volumes: vec![] }, made };
        assert_eq!(heard((&opening(true), None), (&Scene::Shelf, None)), Some(Sound::SetupDone));
        assert_eq!(heard((&opening(false), None), (&Scene::Shelf, None)), Some(Sound::Ready));
        assert_eq!(heard((&Scene::Shelf, None), (&Scene::Pulled, None)), Some(Sound::Trouble));
        assert_eq!(heard((&Scene::Shelf, None), (&Scene::Shelf, full())), Some(Sound::Trouble));
        assert_eq!(heard((&Scene::Shelf, full()), (&Scene::Shelf, None)), None);
        assert_eq!(heard((&Scene::Shelf, None), (&Scene::Shelf, Some(Notice::SignIn))), None);
        assert_eq!(heard((&Scene::PutIn, None), (&Scene::Pick, None)), None);
    }

    #[test]
    fn an_sd_card_has_the_size_on_its_label() {
        let label = |bytes| label_size(bytes).0;
        assert_eq!(
            [63_864_569_856, 31_914_983_424, 15_931_539_456, 256_000_000_000].map(label),
            ["64", "32", "16", "256"]
        );
        assert_eq!(label_size(1_000_204_886_016), ("1".into(), "TB"));
        assert_eq!(label_size(20_000_000_000), ("20".into(), "GB"));
    }

    #[test]
    fn an_sd_card_is_called_something_a_person_knows() {
        let drive = |name: &str, volumes: &[&str]| Drive {
            id: DriveId { path: "/dev/x".into(), size: 1, model: String::new(), serial: String::new(), insertion: 0 },
            name: name.into(),
            volumes: volumes.iter().map(|name| Volume { name: (*name).into(), mounted: None }).collect(),
        };
        let named = |name| called(&drive(name, &["UNTITLED"])).to_owned();
        let names = ["USD", "SL64G", "", "SanDisk Ultra", "Ultra"].map(named);
        assert_eq!(names, ["SD card", "SD card", "SD card", "SanDisk Ultra", "Ultra"]);
        assert_eq!(called(&drive("USD", &["PI-SYSTEM", "BOOTY GAMES"])), "Booty SD");
    }

    #[test]
    fn a_game_that_falls_is_seen_where_it_stood() {
        use booty_outfit::Outfit;
        let all = booty_outfit::pretend::Card::new("/nowhere", 5, Duration::ZERO).shelf().games;
        let keys: Vec<GameKey> = all.iter().map(|game| game.key.clone()).collect();
        for gone in [vec![0], vec![4], vec![0, 1, 3], vec![1, 2, 4], vec![0, 1, 2, 3, 4]] {
            let falling: Vec<CardGame> = gone.iter().map(|&n| all[n].clone()).collect();
            let mut games = all.clone();
            games.retain(|game| !falling.contains(game));
            still_seen(&mut games, &falling, &keys);
            assert_eq!(games, all);
            // Also when they are not gone yet.
            still_seen(&mut games, &falling, &keys);
            assert_eq!(games, all);
        }
    }

    #[test]
    fn a_long_name_breaks_near_its_middle() {
        assert_eq!(halves("Kingston Canvas"), ("Kingston", "Canvas"));
        assert_eq!(halves("SD Card Reader USB"), ("SD Card", "Reader USB"));
        assert_eq!(halves("Ultra"), ("Ultra", ""));
    }

    #[test]
    fn the_bar_shows_what_is_used() {
        let near = |free, size, share: f32| (used(free, size) - share).abs() < 0.001;
        assert!(near(60_200_000_000, 64_000_000_000, 0.059));
        assert!(near(0, 64_000_000_000, 1.0) && near(64, 64, 0.0));
        assert!(near(0, 0, 0.0) && near(9, 8, 0.0));
    }

    #[test]
    fn a_spine_fills_with_its_own_file() {
        assert_eq!(this_file(0, 2, 50, 200), 0.5);
        assert_eq!(this_file(1, 2, 150, 200), 0.5);
        assert_eq!(this_file(1, 2, 90, 200), 0.0);
        assert_eq!(this_file(0, 0, 0, 0), 0.0);
    }

    #[test]
    fn no_word_is_alone_on_the_last_line() {
        let ink = ink::Ink::default();
        let text = "Move the SD card to the Pi. It has 15 games.";
        for width in (300..900).step_by(10) {
            let lines = sentence(&ink, text, width as f32, 28.0);
            assert_eq!(lines.join(" "), text);
            assert_eq!(lines.len(), ink.wrap(text, width as f32, 28.0).len());
            assert!(lines.len() == 1 || lines.last().unwrap().contains(' '), "{width}: {lines:?}");
        }
        assert_eq!(sentence(&ink, "Unpack it", 60.0, 28.0), ["Unpack", "it"]);
    }
}
