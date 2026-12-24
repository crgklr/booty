//! The owner's own pages: settings, the two key pads, the game that loads at power-on, shutting down.

use super::*;
use crate::{
    KeysView, PickView, PowerChoice, SettingsView,
    keys::{Address, Name},
    light,
};
use booty_library::{Credit, FREE_PLAY, Gave};
use booty_proto::{Cabinet, Now, PowerOn, Region, Request};
use std::process::Command;

/// Choices in seconds. Zero is never.
const TIMES: [(&str, [u64; 4]); 3] =
    [("idle_after", [60, 90, 180, 0]), ("dim_after", [300, 600, 1200, 0]), ("off_after", [1800, 2700, 5400, 0])];
/// Which of them count until the owner chooses.
const USUAL: [usize; 3] = [1, 1, 1];
const PICKS: usize = 15;

#[derive(Default)]
pub struct OwnerScreens {
    open: usize,
    address: Address,
    name: Name,
    /// The page of covers to pick from.
    page: usize,
    /// "Check again" was tapped and the answer is not here yet.
    checking: bool,
    leaving: bool,
    leaving_failed: bool,
}

pub fn connect(door: &Door) {
    let view = door.global::<SettingsView>();
    view.on_home(|| with_app(App::go_home));
    view.on_turn_to(|n| {
        with_app(|app| {
            app.owner.open = n as usize;
            app.show_settings();
        });
    });
    view.on_change_name(|| with_app(App::type_name));
    view.on_change_address(|| with_app(App::type_address));
    view.on_set_vertical(|on| {
        with_app(|app| app.set("monitor", if on { "vertical" } else { "horizontal" }.into()));
    });
    view.on_set_key_chip(|on| with_app(|app| app.save_cabinet(|c| c.key_chip = on)));
    view.on_set_free_play(|on| with_app(|app| app.set_free_play(on)));
    view.on_set_region(|n| {
        with_app(|app| {
            if let Some(&region) = REGIONS.get(n as usize) {
                app.save_cabinet(|c| c.region = region);
            }
        });
    });
    view.on_set_system(|n| {
        with_app(|app| {
            if let Some(&system) = SYSTEMS.get(n as usize) {
                app.save_cabinet(|c| c.system = system);
            }
        });
    });
    view.on_check(|| {
        with_app(|app| {
            app.owner.checking = true;
            app.ask(Request::Find);
            app.show_settings();
        });
    });
    view.on_set_power(|choice| with_app(|app| app.set_power(choice)));
    view.on_pick(|| with_app(|app| app.open(Screen::Pick)));
    view.on_set_brightness(|level| {
        with_app(|app| {
            app.set("brightness", level.to_string());
            app.set_light();
        });
    });
    view.on_set_time(|which, choice| {
        with_app(|app| {
            if let Some((name, times)) = TIMES.get(which as usize)
                && let Some(time) = times.get(choice as usize)
            {
                app.set(name, time.to_string());
            }
        });
    });
    view.on_shut_down(|| with_app(|app| app.open(Screen::ShutDown)));
    door.on_shut_down_asked(|| with_app(|app| app.open(Screen::ShutDown)));
    door.on_leaving_stay(|| with_app(App::back));
    door.on_leaving_go(|| with_app(App::shut_down));

    let view = door.global::<KeysView>();
    view.on_key(|key| with_app(|app| app.typed(|a| a.digit(&key), |n| n.key(&key))));
    view.on_erase(|| with_app(|app| app.typed(Address::erase, Name::erase)));
    view.on_next(|| with_app(|app| app.typed(Address::next, |_| {})));
    view.on_pick_part(|n| with_app(|app| app.typed(|a| a.pick(n as usize), |_| {})));
    view.on_cancel(|| with_app(App::back));
    view.on_save(|| with_app(App::save_typed));

    let view = door.global::<PickView>();
    view.on_back(|| with_app(App::back));
    view.on_pick(|n| {
        with_app(|app| {
            if let Some(game) = app.to_send(app.owner.page * PICKS + n as usize) {
                app.ask(Request::SetPowerOn { power_on: PowerOn::Game { game } });
                app.back();
            }
        });
    });
    door.on_pick_more(|| {
        with_app(|app| {
            app.owner.page = (app.owner.page + 1) % app.stock.games.len().div_ceil(PICKS).max(1);
            app.show_pick();
        });
    });
}

/// The systems a game can be sent to. Atomiswave has no way in: its games here are the ones made over for NAOMI.
pub(super) const SYSTEMS: [System; 4] = [System::Naomi, System::Naomi2, System::Triforce, System::Chihiro];

pub(super) fn system_names() -> ModelRc<SharedString> {
    model(SYSTEMS.iter().map(|&s| system_name(s).into()).collect())
}

/// -1 for one that is not offered.
pub(super) fn system_place(system: System) -> i32 {
    SYSTEMS.iter().position(|s| *s == system).map_or(-1, |n| n as i32)
}

/// In the order `Say.regions` names them.
pub(super) const REGIONS: [Region; 5] = [Region::Japan, Region::Usa, Region::Export, Region::Korea, Region::Australia];

pub(super) fn region_place(region: Region) -> i32 {
    REGIONS.iter().position(|r| *r == region).unwrap_or(0) as i32
}

impl App {
    /// Keeps a setting and shows it at once.
    fn set(&mut self, name: &'static str, value: String) {
        self.stock.set(name, value.clone());
        self.change(move |library| library.set_setting(name, &value));
        self.show_settings();
    }

    fn set_free_play(&mut self, on: bool) {
        let value = if on { "1" } else { "0" };
        self.stock.set(FREE_PLAY, value.into());
        if let Some(store) = &self.store {
            store.change_games(move |library| library.set_setting(FREE_PLAY, value));
        }
        self.show_settings();
    }

    pub(super) fn brightness(&self) -> u8 {
        self.stock.setting("brightness").and_then(|v| v.parse().ok()).unwrap_or(light::LEVELS)
    }

    fn time_chosen(&self, which: usize) -> usize {
        let (name, times) = TIMES[which];
        let kept = self.stock.setting(name).and_then(|v| v.parse::<u64>().ok());
        kept.and_then(|kept| times.iter().position(|&t| t == kept)).unwrap_or(USUAL[which])
    }

    pub(super) fn times(&self) -> light::Times {
        let time = |which: usize| {
            let seconds = TIMES[which].1[self.time_chosen(which)];
            (seconds > 0).then(|| Duration::from_secs(seconds))
        };
        light::Times { gameplay: time(0), dim: time(1), off: time(2) }
    }

    /// The cabinet as it is set up, or a new one.
    fn cabinet(&self) -> Cabinet {
        let known = self.state.as_ref().and_then(|s| s.cabinet.clone());
        known.unwrap_or_else(|| Cabinet {
            name: self.door().map(|d| d.global::<Say>().invoke_first_name().into()).unwrap_or_default(),
            address: self.setup.address.clone().unwrap_or_default(),
            system: self.setup.system,
            // Without a chip Booty keeps the game's timer from running out, which does no harm where there is one.
            key_chip: false,
            skip_memory_check: false,
            region: self.setup.region,
        })
    }

    fn save_cabinet(&mut self, change: impl FnOnce(&mut Cabinet)) {
        let mut cabinet = self.cabinet();
        change(&mut cabinet);
        if !cabinet.address.is_empty() {
            self.ask(Request::SetCabinet { cabinet });
        }
    }

    pub(super) fn use_address(&mut self, address: String) {
        self.save_cabinet(|c| c.address = address);
    }

    fn set_power(&mut self, choice: PowerChoice) {
        let power_on = match choice {
            PowerChoice::Nothing => PowerOn::Nothing,
            PowerChoice::Last => PowerOn::LastPlayed,
            // Which one is a question of its own.
            PowerChoice::One => return self.open(Screen::Pick),
        };
        self.ask(Request::SetPowerOn { power_on });
    }

    pub(super) fn checked(&mut self) {
        self.owner.checking = false;
    }

    pub(super) fn show_settings(&mut self) {
        let Some(door) = self.door() else { return };
        let (view, say) = (door.global::<SettingsView>(), door.global::<Say>());
        view.set_open(self.owner.open as i32);
        let cabinet = self.state.as_ref().and_then(|s| s.cabinet.clone());
        view.set_name(cabinet.as_ref().map(|c| c.name.as_str()).unwrap_or_default().into());
        view.set_address(cabinet.as_ref().map(|c| c.address.as_str()).unwrap_or_default().into());
        view.set_system(cabinet.as_ref().map(|c| system_name(c.system)).unwrap_or_default().into());
        view.set_key_chip(cabinet.as_ref().is_some_and(|c| c.key_chip));
        view.set_free_play(self.stock.setting(FREE_PLAY) != Some("0"));
        let region = cabinet.as_ref().map(|c| c.region).unwrap_or_default();
        view.set_systems(system_names());
        view.set_system_place(cabinet.as_ref().map_or(-1, |c| system_place(c.system)));
        view.set_regions(say.invoke_regions());
        view.set_region(region_place(region));
        view.set_vertical(self.stock.setting("monitor") == Some("vertical"));
        let system = cabinet.as_ref().map(|c| c.system);
        let painting = match system {
            Some(system) if self.stock.system(Some(system)).is_none() => Self::painting(Some(system), 200, 200),
            system => self.detail(system, 200, 200),
        };
        view.set_painting(self.pictures.get(&painting).unwrap_or_default());
        let now = self.state.as_ref().map(|s| s.now.clone());
        let connected = !matches!(now, None | Some(Now::NoCabinet | Now::Unreachable { .. }));
        let words = if self.owner.checking { say.invoke_looking() } else { say.invoke_connected(connected) };
        view.set_connection(words);
        let on_it = if let Some(Now::Loaded { game, .. }) = now {
            say.invoke_on_it(self.look_of(&game).title)
        } else {
            "".into()
        };
        view.set_on_it(on_it);

        let power_on = self.state.as_ref().map(|s| s.power_on.clone()).unwrap_or_default();
        view.set_power(match &power_on {
            PowerOn::Nothing => PowerChoice::Nothing,
            PowerOn::LastPlayed => PowerChoice::Last,
            PowerOn::Game { .. } => PowerChoice::One,
        });
        let one = if let PowerOn::Game { game } = &power_on { Some(game.clone()) } else { None };
        let chosen = one.as_ref().and_then(|g| self.stock.find_sent(g));
        view.set_one_title(one.map(|g| g.title.into()).unwrap_or_default());
        view.set_one_picture(self.square(chosen));
        let recent = self.stock.recent;
        view.set_last_title(
            recent.and_then(|n| self.stock.game(n)).map(|g| g.title.as_str()).unwrap_or_default().into(),
        );
        view.set_last_picture(self.square(recent));

        view.set_brightness(self.brightness().into());
        let label = |&seconds: &u64| match seconds {
            0 => say.invoke_never(),
            s if s % 60 == 0 => say.invoke_minutes((s / 60) as i32),
            s => say.invoke_seconds(s as i32),
        };
        let times = |which: usize| model(TIMES[which].1.iter().map(label).collect());
        view.set_idle_times(times(0));
        view.set_dim_times(times(1));
        view.set_off_times(times(2));
        view.set_idle_after(self.time_chosen(0) as i32);
        view.set_dim_after(self.time_chosen(1) as i32);
        view.set_off_after(self.time_chosen(2) as i32);

        view.set_games(self.stock.games.len() as i32);
        let (used, free) = self.stock.space;
        view.set_space(say.invoke_space(size(&say, used), size(&say, free)));
        let mut damaged = self.stock.games.iter().map(|page| &page.game).filter(|g| g.damaged);
        let first = damaged.next().map(|g| g.title.clone());
        let more = damaged.count() as i32;
        view.set_damaged(first.map(|title| say.invoke_file_damaged(title.into(), more)).unwrap_or_default());
        let pictures = (0..self.stock.games.len().min(4)).map(|n| self.square(Some(n))).collect();
        put(&view.get_pictures(), pictures, |m| view.set_pictures(m));
        self.show_credits(&view, &say);
        self.show_arcade(&view);
    }

    fn show_credits(&self, view: &SettingsView<'_>, say: &Say<'_>) {
        let all = &self.stock.credits;
        let join = |gives: &dyn Fn(&Credit) -> bool| {
            names(all.iter().filter(|c| gives(c)), |a, b| say.invoke_both(a.into(), b.into()).into())
        };
        let from = |gave: &[Gave]| join(&|c| gave.iter().any(|g| c.gave.contains(g)));
        let mut thanks = Vec::new();
        if !all.is_empty() {
            thanks.push(say.invoke_tools_by(from(&[Gave::Tools]).into()));
            thanks.push(say.invoke_art_from(from(&[Gave::Words, Gave::Pictures]).into(), from(&[Gave::Video]).into()));
        }
        view.set_thanks(model(thanks));
        view.set_facts_from(join(&|c| c.gave == [Gave::Facts]).into());
    }

    /// A game's square picture, or else the arcade.
    fn square(&mut self, n: Option<usize>) -> slint::Image {
        let game = n.and_then(|n| self.stock.game(n)).cloned();
        let square = game.as_ref().and_then(|g| g.square.as_ref()).map(|p| Cut::of(p, 200, 200));
        let bare = self.detail(game.and_then(|g| g.system), 200, 200);
        self.pictures.get_or(square, bare).unwrap_or_default()
    }

    fn show_arcade(&mut self, view: &SettingsView<'_>) {
        let height = if self.on_stage(Kind::ShutDown) { 600 } else { 300 };
        view.set_arcade(self.pictures.get(&Self::painting(None, 800, height)).unwrap_or_default());
    }

    // ---- the key pads

    pub(super) fn type_address(&mut self) {
        self.owner.address = Address::new(&self.cabinet().address);
        self.open(Screen::Address);
    }

    pub(super) fn type_name(&mut self) {
        self.owner.name = Name::new(&self.cabinet().name);
        self.open(Screen::Name);
    }

    fn typed(&mut self, address: impl FnOnce(&mut Address), name: impl FnOnce(&mut Name)) {
        match self.nav.now() {
            Screen::Address => address(&mut self.owner.address),
            Screen::Name => name(&mut self.owner.name),
            _ => return,
        }
        self.show_keys();
    }

    pub(super) fn show_keys(&mut self) {
        let Some(door) = self.door() else { return };
        let view = door.global::<KeysView>();
        put(&view.get_parts(), self.owner.address.parts.iter().map(Into::into).collect(), |m| view.set_parts(m));
        view.set_part(self.owner.address.part as i32);
        view.set_text(self.owner.name.0.as_str().into());
        view.set_complete(match self.stage.now() {
            Kind::Address => self.owner.address.finished().is_some(),
            _ => self.owner.name.finished().is_some(),
        });
    }

    fn save_typed(&mut self) {
        match self.nav.now() {
            Screen::Address => {
                if let Some(address) = self.owner.address.finished() {
                    if self.has_no_cabinet() {
                        self.setup.typed(address);
                    } else {
                        self.use_address(address);
                    }
                }
            }
            Screen::Name => {
                if let Some(name) = self.owner.name.finished() {
                    self.save_cabinet(|c| c.name = name);
                }
            }
            _ => return,
        }
        self.back();
    }

    pub(super) fn show_pick(&mut self) {
        let Some(door) = self.door() else { return };
        let pages = self.stock.games.len().div_ceil(PICKS).max(1);
        self.owner.page = self.owner.page.min(pages - 1);
        let first = self.owner.page * PICKS;
        let mut covers = Vec::new();
        let mut titles = Vec::new();
        for n in first..(first + PICKS).min(self.stock.games.len()) {
            let game = &self.stock.games[n].game;
            titles.push(game.main_title.clone());
            let cover = game.cover.as_ref().map(|c| Cut::of(c, 200, 267));
            covers.push(cover.and_then(|cut| self.pictures.get(&cut)).unwrap_or_default());
        }
        let view = door.global::<PickView>();
        put(&view.get_covers(), covers, |m| view.set_covers(m));
        door.set_pick_titles(lines(titles));
        door.set_pick_pages(pages as i32);
    }

    // ---- shutting down

    pub(super) fn show_shut_down(&mut self) {
        let Some(door) = self.door() else { return };
        let loading = matches!(crate::trip::strip(self.state.as_ref()), Some(s) if !matches!(s, crate::trip::Strip::OnTheCabinet(_)));
        let game = self.trips.last.as_ref().filter(|_| loading).map(|t| t.game.title.as_str()).unwrap_or_default();
        door.set_leaving_while(game.into());
        door.set_leaving_failed(self.owner.leaving_failed);
        let view = door.global::<SettingsView>();
        view.set_leaving(self.owner.leaving);
        self.show_arcade(&view);
    }

    fn shut_down(&mut self) {
        (self.owner.leaving, self.owner.leaving_failed) = (true, false);
        self.show_shut_down();
        let asked = thread::Builder::new().name("shut down".into()).spawn(|| {
            let done = Command::new("systemctl").arg("poweroff").output();
            let fine = matches!(&done, Ok(done) if done.status.success());
            if !fine {
                log::error!("could not shut down: {done:?}");
                later(App::could_not_shut_down);
            }
        });
        if asked.is_err() {
            self.could_not_shut_down();
        }
    }

    fn could_not_shut_down(&mut self) {
        (self.owner.leaving, self.owner.leaving_failed) = (false, true);
        self.show_shut_down();
    }
}

/// "MAME, Flycast and Dolphin". `both` joins the last two in the owner's language.
fn names<'a>(given: impl Iterator<Item = &'a Credit>, both: impl Fn(&str, &str) -> String) -> String {
    let given: Vec<&str> = given.map(|credit| credit.name.as_str()).collect();
    match given.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).into(),
        Some((last, before)) => both(&before.join(", "), last),
    }
}

fn size(say: &Say<'_>, bytes: u64) -> SharedString {
    let tenths = bytes / 100_000_000;
    match tenths {
        0..=9 => say.invoke_megabytes((bytes / 1_000_000) as i32),
        10..=99 => say.invoke_gigabytes(slint::format!("{}.{}", tenths / 10, tenths % 10)),
        _ => say.invoke_gigabytes(slint::format!("{}", tenths / 10)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_joined_as_in_a_sentence() {
        let credit = |name: &str| Credit { name: name.into(), url: None, gave: vec![Gave::Facts] };
        let all = [credit("MAME"), credit("Flycast"), credit("Dolphin")];
        let join = |n: usize| names(all[..n].iter(), |a, b| format!("{a} and {b}"));
        assert_eq!([join(0), join(1), join(2), join(3)], ["", "MAME", "MAME and Flycast", "MAME, Flycast and Dolphin"]);
    }
}
