//! Whatever the cabinet is doing: loading, playing, or what went wrong. Everything said here comes from the
//! service's state, or from its answer to a request.

use super::*;
use crate::{
    Act, Action, CabinetScene, CabinetView, TroubleLayout,
    slam::{Meter, Rect},
    trip::{End, News, Stage, View},
    trouble,
};
use booty_library::{GameKey, PlayResult};
use booty_proto::{FailedOption, Game, Now, Problem, Region, Request};

/// The note under the meter's number is this wide.
const NOTE: f32 = 176.0;
/// How long the service may be silent, or unsure, before the screen says so.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct LoadingScreen {
    /// A send the service has not answered yet.
    asked: Option<Game>,
    /// A send the service turned down, and how many times in a row.
    refused: Option<(Game, Problem, u32)>,
    meter: Option<Meter>,
    /// Since when nothing is known.
    silent: Option<Instant>,
}

impl LoadingScreen {
    pub fn ask(&mut self, game: Game, from: Rect) {
        self.asked = Some(game);
        self.meter = Some(Meter::from_play(from));
        self.silent = None;
    }

    pub fn forget(&mut self) {
        (self.asked, self.refused) = (None, None);
    }

    fn refuse(&mut self, problem: Problem) -> Option<(Game, Problem)> {
        let game = self.asked.take()?;
        let before = self.refused.as_ref().filter(|(g, ..)| g.file == game.file).map_or(0, |(.., times)| *times);
        self.refused = Some((game.clone(), problem.clone(), before + 1));
        Some((game, problem))
    }
}

pub fn connect(door: &Door) {
    let view = door.global::<CabinetView>();
    view.on_act(|act| with_app(|app| app.act(act)));
    view.on_cancel(|| with_app(App::cancel));
    view.on_leave(|| with_app(App::go_home));
    view.on_change_game(|| {
        with_app(|app| {
            let game = app.loaded_game();
            app.nav.open(Screen::Home);
            app.open_shelf(Default::default(), game, None);
        });
    });
    door.on_cancel_kept(|| with_app(App::back));
    door.on_cancel_sure(|| {
        with_app(|app| {
            app.trips.cancel();
            app.ask(Request::Cancel);
            app.back();
        });
    });
}

impl App {
    pub(super) fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::State(state) => self.hear_state(*state),
            Heard::Found(addresses) => self.found(addresses),
            Heard::Refused(problem) => self.hear_refusal(problem),
            Heard::Gone => {
                if self.state.take().is_some() {
                    self.settle_cabinet();
                }
            }
        }
    }

    fn hear_state(&mut self, state: State) {
        if let Some(news) = self.trips.hear(&state) {
            self.write_history(news);
        }
        let failed = matches!(state.now, Now::Failed { .. });
        let was_failed = matches!(self.state.as_ref().map(|s| &s.now), Some(Now::Failed { .. }));
        if failed && !was_failed || self.is_working(&state) {
            self.loading.forget();
        }
        self.state = Some(state);
        // The region decides which settings some games have.
        if let Some(store) = &self.store {
            store.set_region(self.region());
        }
        self.note_loaded();
        // A failure comes to the front, wherever its owner wandered off to meanwhile.
        let typing = matches!(self.nav.now(), Screen::Splash | Screen::Address | Screen::Name | Screen::ShutDown);
        if failed && !was_failed && !typing {
            self.nav.open(Screen::Cabinet);
            self.arrive();
        }
        self.meet_cabinet();
        self.settle_cabinet();
    }

    /// The game on the cabinet is the one played last, before the owner's history says so.
    pub(super) fn note_loaded(&mut self) {
        self.stock.recent = self.loaded_game().or(self.stock.recent);
    }

    /// What the cabinet is set to, or what one not set up yet counts as.
    pub(super) fn region(&self) -> Region {
        self.state.as_ref().and_then(|s| s.cabinet.as_ref()).map_or_else(Region::default, |c| c.region)
    }

    fn is_working(&self, state: &State) -> bool {
        matches!(state.now, Now::Starting { .. } | Now::Preparing { .. } | Now::Sending { .. } | Now::Checking { .. })
    }

    /// After the splash: a failure that happened before the door started is still news.
    pub(super) fn catch_up(&mut self) {
        if matches!(self.state.as_ref().map(|s| &s.now), Some(Now::Failed { .. })) {
            self.open(Screen::Cabinet);
        }
        self.meet_cabinet();
    }

    fn hear_refusal(&mut self, problem: Problem) {
        log::warn!("refused: {problem:?}");
        if let Some((game, problem)) = self.loading.refuse(problem) {
            match problem {
                Problem::WrongSystem { needs } => {
                    self.loading.forget();
                    self.refuse_system(&game, needs);
                }
                Problem::Busy => self.loading.forget(),
                _ => {}
            }
        }
        self.found(Vec::new());
        self.settle_cabinet();
    }

    /// Brings every screen in line with what is now known about the cabinet.
    fn settle_cabinet(&mut self) {
        let view = self.cabinet_view();
        if *self.nav.now() == Screen::Cancel && !matches!(view, View::Loading(_)) {
            self.back();
        }
        if *self.nav.now() == Screen::Cabinet && view == View::Nothing {
            self.back();
        }
        if *self.nav.now() == Screen::Cabinet && self.nav.find(Kind::Replace).is_some() {
            self.nav.forget(Kind::Replace);
        }
        self.show_strip();
        self.refresh();
        self.choose_clip();
    }

    fn cabinet_view(&self) -> View {
        if self.loading.asked.is_some() {
            return View::Loading(Stage::Starting);
        }
        if let Some((game, problem, failures)) = &self.loading.refused {
            return View::Failed { game: game.clone(), problem: problem.clone(), failures: *failures };
        }
        self.state.as_ref().map_or(View::Unsure, |state| self.trips.view(state))
    }

    fn loaded_game(&self) -> Option<usize> {
        let Some(Now::Loaded { game, .. }) = self.state.as_ref().map(|s| &s.now) else { return None };
        self.stock.find_sent(game)
    }

    /// The game the cabinet's screen is about.
    fn cabinet_game(&self) -> Option<Game> {
        match self.cabinet_view() {
            View::Playing(game) | View::Failed { game, .. } => Some(game),
            _ => self.loading.asked.clone().or_else(|| self.trips.last.as_ref().map(|t| t.game.clone())),
        }
    }

    pub(super) fn show_cabinet(&mut self) {
        let (Some(door), Some(game)) = (self.door(), self.cabinet_game()) else { return };
        let view = door.global::<CabinetView>();
        let known = self.cabinet_view();
        if !matches!(known, View::Unsure) {
            self.loading.silent = None;
        }
        view.set_look(self.look_of(&game));
        match known {
            View::Nothing => {}
            View::Loading(stage) => self.show_loading(&view, &game, stage),
            View::Playing(_) => {
                self.loading.meter = None;
                view.set_flyer(self.sent_poster(&game, 600, screen::tall() as u32));
                view.set_scene(CabinetScene::Playing);
            }
            View::Canceled => self.show_canceled(&view, &game),
            View::Failed { problem, failures, .. } => self.show_trouble(&view, &game, &problem, failures),
            View::Unsure => {
                let since = *self.loading.silent.get_or_insert_with(Instant::now);
                if since.elapsed() > PATIENCE {
                    self.show_trouble(&view, &game, &Problem::CannotReach, 1);
                } else {
                    let stopping = self.trips.last.as_ref().is_some_and(|t| t.canceled);
                    let note =
                        if stopping { door.global::<Say>().invoke_stopping().to_string() } else { String::new() };
                    self.show_meter(&view, &game, String::new(), &note);
                }
            }
        }
    }

    fn show_loading(&mut self, view: &CabinetView<'_>, game: &Game, stage: Stage) {
        let Some(door) = self.door() else { return };
        let say = door.global::<Say>();
        let percent = if let Stage::Sending { percent, .. } = stage { percent } else { 0 };
        let level = if stage == Stage::Checking { 100 } else { percent };
        self.loading.meter.get_or_insert_with(|| Meter::at(level.into())).fill_to(level);
        view.set_percent(level.into());
        let canceled = self.trips.last.as_ref().is_some_and(|t| t.canceled) && self.loading.asked.is_none();
        let (count, note) = match stage {
            _ if canceled => (String::new(), say.invoke_stopping()),
            Stage::Starting => (String::new(), say.invoke_starting()),
            Stage::Preparing if game.options.unlock => (String::new(), say.invoke_unlocking()),
            Stage::Preparing => (String::new(), say.invoke_preparing()),
            // It has not taken in anything yet: it may still be restarting.
            Stage::Sending { percent: 0, seconds: None } => (String::new(), say.invoke_starting()),
            Stage::Sending { percent, seconds } => {
                let left = seconds.map(|s| say.invoke_time_left(i32::try_from(s).unwrap_or(i32::MAX)));
                (format!("{percent}%"), left.unwrap_or_default())
            }
            Stage::Checking => (String::new(), say.invoke_checking()),
        };
        // With no number that climbs, something else has to show that Booty is at work.
        view.set_busy(count.is_empty());
        self.show_meter(view, game, count, &note);
        self.wake();
    }

    fn show_meter(&mut self, view: &CabinetView<'_>, game: &Game, count: String, note: &str) {
        view.set_still(self.sent_first_frame(game, screen::wide() as u32, screen::tall() as u32));
        view.set_count(count.into());
        view.set_note(lines(self.ink.note_lines(note, NOTE, 28.0)));
        view.set_scene(CabinetScene::Loading);
        self.place_meter();
    }

    fn place_meter(&mut self) {
        let (Some(door), Some(meter)) = (self.door(), &self.loading.meter) else { return };
        let (view, fill) = (door.global::<CabinetView>(), meter.fill());
        view.set_fill_x(fill.x);
        view.set_fill_y(fill.y);
        view.set_fill_width(fill.width);
        view.set_fill_height(fill.height);
        view.set_settled(meter.settled());
    }

    pub(super) fn loading_frame(&mut self, time: Duration) -> bool {
        let Some(meter) = self.loading.meter.as_mut().filter(|m| m.moving()) else { return false };
        meter.frame(time);
        self.place_meter();
        true
    }

    fn show_canceled(&mut self, view: &CabinetView<'_>, game: &Game) {
        self.loading.meter = None;
        let old = self.trips.last.as_ref().and_then(|t| t.replaces.clone());
        let width = if old.is_some() { 640 } else { 1280 };
        view.set_art(self.sent_still(game, width, 400));
        if let Some(old) = &old {
            view.set_old_art(self.sent_still(old, 640, 400));
        }
        view.set_old(old.map_or_else(|| plain_look(String::new()), |old| self.look_of(&old)));
        view.set_scene(CabinetScene::Canceled);
    }

    fn show_trouble(&mut self, view: &CabinetView<'_>, game: &Game, problem: &Problem, failures: u32) {
        let Some(door) = self.door() else { return };
        let plan = trouble::plan(problem, failures);
        self.loading.meter = None;
        let say = door.global::<Say>();
        let title = self.look_of(game).title;
        let trip = self.trips.last.as_ref().filter(|t| t.game == *game && self.loading.refused.is_none());
        let percent = trip.map_or(0, |t| t.percent.into());
        // Only the state may say what is on the cabinet, and only a send that began has cleared it.
        let cleared = trip.is_some_and(|t| t.cleared);
        let times = i32::try_from(failures).unwrap_or(i32::MAX);
        let (heading, mut text) = match problem {
            Problem::CannotReach if cleared => (say.invoke_reach_title(), vec![say.invoke_reach_later()]),
            Problem::CannotReach => (say.invoke_reach_title(), vec![say.invoke_reach()]),
            Problem::MemoryCheckFailed => (say.invoke_check_title(), vec![say.invoke_check_failed(title.clone())]),
            Problem::NeedsPowerCycle => (say.invoke_power_title(), vec![say.invoke_power(title.clone())]),
            Problem::FileDamaged => {
                (say.invoke_damaged_title(), vec![say.invoke_damaged(title.clone()), say.invoke_copy_again()])
            }
            Problem::FileMissing => {
                (say.invoke_missing_title(), vec![say.invoke_missing(title.clone()), say.invoke_copy_again()])
            }
            Problem::UnlockFailed => (say.invoke_unlock_title(), vec![say.invoke_unlock(title.clone())]),
            Problem::OptionFailed { option } => match option {
                FailedOption::FreePlay => {
                    (say.invoke_free_play_title(), vec![say.invoke_free_play_failed(title.clone())])
                }
                FailedOption::MuteAttract => (say.invoke_mute_title(), vec![say.invoke_mute_failed(title.clone())]),
                FailedOption::Setting { name } => {
                    (say.invoke_setting_title(), vec![say.invoke_setting_failed(name.into(), title.clone())])
                }
            },
            Problem::TooBig { .. } => {
                let (needs, has) = page::too_big(problem);
                (say.invoke_big_title(), vec![say.invoke_big(title.clone(), needs, has)])
            }
            Problem::WrongSystem { needs } => (
                lines(self.ink.name_lines(&say.invoke_needs(system_name(*needs).into()))),
                vec![self.wrong_system(*needs, &say).into()],
            ),
            _ if cleared => (say.invoke_stopped_title(), vec![say.invoke_stopped(title.clone(), percent, times)]),
            _ => (say.invoke_stopped_title(), vec![say.invoke_not_started(title.clone())]),
        };
        let still_there = match self.state.as_ref().map(|s| &s.now) {
            // A send that was refused changes nothing.
            Some(Now::Loaded { game, .. }) => Some(game),
            Some(Now::Failed { still_loaded, .. }) => still_loaded.as_ref(),
            _ => None,
        };
        if let Some(there) = still_there {
            text.insert(1, say.invoke_still_on(self.look_of(there).title));
        } else if cleared && !matches!(problem, Problem::NeedsPowerCycle) {
            text.push(say.invoke_cleared());
        }
        if plan.layout != TroubleLayout::Card {
            // One paragraph there; three on the card.
            text = vec![text.join(" ").into()];
        }
        let address = self.state.as_ref().and_then(|s| s.cabinet.as_ref()).map(|c| c.address.clone());
        let action = |act: Act| {
            let (text, more) = match act {
                Act::None if problem == &Problem::NeedsPowerCycle => (say.invoke_watching(), SharedString::new()),
                Act::None | Act::PutBack => Default::default(),
                Act::Home => (say.invoke_not_now(), SharedString::new()),
                Act::Back => (say.invoke_back(), SharedString::new()),
                Act::Again => (say.invoke_try_again(), SharedString::new()),
                Act::AgainWithout => (say.invoke_play_without(*problem == Problem::UnlockFailed), SharedString::new()),
                Act::Pick if act == plan.acts[0] => (say.invoke_pick_another_loud(), SharedString::new()),
                Act::Pick => (say.invoke_pick_another(), SharedString::new()),
                Act::Address => (address.clone().unwrap_or_default().into(), say.invoke_address_tried()),
                Act::ShutDown => (say.invoke_shut_down(), SharedString::new()),
                Act::Stop => (say.invoke_stop(), SharedString::new()),
            };
            Action { act, text, more }
        };
        let shown = plan
            .acts
            .iter()
            .enumerate()
            .filter(|(n, act)| *n < 2 || **act != Act::None && (**act != Act::Address || address.is_some()));
        view.set_actions(model(shown.map(|(_, &act)| action(act)).collect()));
        view.set_title(heading);
        view.set_text(model(text));
        view.set_layout(plan.layout);
        match plan.layout {
            TroubleLayout::Card => view.set_still(self.sent_first_frame(game, 800, 600)),
            TroubleLayout::Geese => {}
            TroubleLayout::Waiting | TroubleLayout::Power => view.set_art(self.sent_poster(game, 380, 480)),
        }
        view.set_scene(CabinetScene::Trouble);
    }

    fn sent_first_frame(&mut self, game: &Game, width: u32, height: u32) -> slint::Image {
        let n = self.stock.find_sent(game).unwrap_or(usize::MAX);
        self.first_frame(n, width, height)
    }

    pub(super) fn sent_poster(&mut self, game: &Game, width: u32, height: u32) -> slint::Image {
        let n = self.stock.find_sent(game).unwrap_or(usize::MAX);
        self.poster(n, width, height)
    }

    fn cancel(&mut self) {
        match self.cabinet_view() {
            // Nothing has been sent yet, so there is nothing to ask about.
            View::Loading(Stage::Starting | Stage::Preparing) => self.stop_send(),
            // Nothing has reached the cabinet, whatever the service calls it.
            View::Loading(Stage::Sending { .. }) if self.trips.last.as_ref().is_some_and(|t| !t.cleared) => {
                self.stop_send();
            }
            View::Loading(_) if self.trips.last.as_ref().is_some_and(|t| !t.canceled) => self.open(Screen::Cancel),
            _ => {}
        }
    }

    fn stop_send(&mut self) {
        self.trips.cancel();
        self.ask(Request::Cancel);
        self.loading.forget();
        self.back();
    }

    fn act(&mut self, act: Act) {
        let (game, view) = (self.cabinet_game(), self.cabinet_view());
        let old = self.trips.last.as_ref().and_then(|t| t.replaces.clone());
        let from = match &view {
            View::Canceled if act == Act::PutBack => Rect::new(0.0, 600.0, 640.0, screen::foot()),
            View::Canceled if old.is_some() => Rect::new(640.0, 600.0, 640.0, screen::foot()),
            View::Canceled => Rect::new(0.0, 600.0, 1280.0, screen::foot()),
            _ => Rect::new(900.0, 600.0, 380.0, screen::foot()),
        };
        match (act, game) {
            (Act::Again, Some(game)) => return self.send(game, from),
            (Act::AgainWithout, Some(game)) => {
                let View::Failed { problem, .. } = view else { return };
                let game = self.without(game, &problem);
                return self.send(game, from);
            }
            (Act::PutBack, _) => {
                if let Some(old) = old {
                    self.send(old, from);
                }
                return;
            }
            (Act::Address, _) => return self.type_address(),
            (Act::ShutDown, _) => return self.open(Screen::ShutDown),
            _ => {}
        }
        // The rest leave the failure behind.
        if matches!(self.state.as_ref().map(|s| &s.now), Some(Now::Failed { .. })) {
            self.ask(Request::Cancel);
        }
        self.loading.forget();
        match act {
            Act::Back => self.back(),
            Act::Pick => {
                self.nav.open(Screen::Home);
                self.open_all();
            }
            _ => self.go_home(),
        }
    }

    /// Once a second: a silence that lasts too long is said out loud.
    pub(super) fn watch_silence(&mut self) {
        if self.loading.silent.is_some_and(|since| since.elapsed() > PATIENCE) && self.on_stage(Kind::Cabinet) {
            self.show_cabinet();
        }
    }

    pub(super) fn cabinet_reel(&self) -> Option<Reel> {
        let game = self.cabinet_game().and_then(|g| self.stock.find_sent(&g));
        let plays = match self.cabinet_view() {
            View::Loading(_) | View::Unsure => true,
            View::Failed { problem, failures, .. } => trouble::plan(&problem, failures).layout == TroubleLayout::Card,
            _ => false,
        };
        Some(game.filter(|_| plays).map_or(Reel { games: Vec::new(), at: 0, width: 1, height: 1 }, |n| {
            Reel::one(n, screen::wide() as u32, screen::tall() as u32)
        }))
    }

    /// What was sent, when, and how it ended, for the owner's history.
    fn write_history(&mut self, news: News) {
        let play = self.play.clone();
        match news {
            News::Began => {
                let Some(key) = self.trips.last.as_ref().map(|t| key_of(&t.game)) else { return };
                self.change(move |library| {
                    let id = library.start_play(&key, None)?;
                    *play.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
                    Ok(())
                });
            }
            News::Ended(end, speed) => {
                let result = match end {
                    End::Loaded => PlayResult::Loaded,
                    End::Failed => PlayResult::Failed,
                    End::Canceled => PlayResult::Cancelled,
                };
                self.change(move |library| match play.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    Some(id) => library.finish_play(id, result, speed),
                    None => Ok(()),
                });
            }
        }
    }
}

fn key_of(game: &Game) -> GameKey {
    let name = || game.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    game.id.map_or_else(|| GameKey::File(name()), GameKey::Catalog)
}
