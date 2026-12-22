//! The first start: finding the cabinet, then showing the games that were found.

use super::*;
use crate::{SetupStep, SetupView, Slim};
use booty_proto::{Now, Region, Request};

/// Between one search and the next.
const LOOK_AGAIN: Duration = Duration::from_secs(3);
const DONE: &str = "1";

pub struct SetupScreen {
    searching: bool,
    searched: Option<Instant>,
    pub address: Option<String>,
    /// The owner typed the address, so nothing says yet that a cabinet is there.
    typed: bool,
    /// What the new cabinet is, and what it is set to.
    pub system: System,
    pub region: Region,
}

impl Default for SetupScreen {
    fn default() -> Self {
        Self {
            searching: false,
            searched: None,
            address: None,
            typed: false,
            system: System::Naomi,
            region: Region::default(),
        }
    }
}

impl SetupScreen {
    pub fn typed(&mut self, address: String) {
        (self.address, self.typed) = (Some(address), true);
    }

    fn found(&mut self, addresses: Vec<String>) {
        self.searching = false;
        // The owner knows better than a search that was still running.
        if !self.typed {
            self.address = addresses.into_iter().next().or(self.address.take());
        }
    }
}

pub fn connect(door: &Door) {
    let view = door.global::<SetupView>();
    view.on_use(|| {
        with_app(|app| {
            if let Some(address) = app.setup.address.clone() {
                app.use_address(address);
            }
        });
    });
    view.on_set_region(|n| {
        with_app(|app| {
            app.setup.region = owner::REGIONS.get(n as usize).copied().unwrap_or_default();
            app.show_setup();
        });
    });
    view.on_set_system(|n| {
        with_app(|app| {
            app.setup.system = owner::SYSTEMS.get(n as usize).copied().unwrap_or(System::Naomi);
            app.show_setup();
        });
    });
    view.on_type_address(|| with_app(App::type_address));
    view.on_start(|| {
        with_app(|app| {
            app.stock.set("set_up", DONE.into());
            app.change(|library| library.set_setting("set_up", DONE));
            app.go_home();
        });
    });
}

impl App {
    pub(super) fn has_no_cabinet(&self) -> bool {
        matches!(self.state.as_ref().map(|s| &s.now), Some(Now::NoCabinet))
    }

    /// Opens the first-time setup when there is no cabinet, and leaves it when it is done.
    pub(super) fn meet_cabinet(&mut self) {
        if !self.is_stocked {
            return;
        }
        match self.nav.now() {
            Screen::Home if self.has_no_cabinet() => self.open(Screen::Setup),
            // With no games there is nothing to show off, and Geese says what to do.
            Screen::Setup if !self.has_no_cabinet() && self.state.is_some() && self.stock.games.is_empty() => {
                self.go_home();
            }
            Screen::Setup => self.show_setup(),
            _ => {}
        }
    }

    pub(super) fn found(&mut self, addresses: Vec<String>) {
        self.setup.found(addresses);
        self.checked();
        self.refresh();
    }

    /// Once a second: looks for the cabinet until it is found.
    pub(super) fn keep_looking(&mut self) {
        let waited = self.setup.searched.is_none_or(|last| last.elapsed() > LOOK_AGAIN);
        if *self.nav.now() == Screen::Setup
            && self.has_no_cabinet()
            && self.setup.address.is_none()
            && !self.setup.searching
            && waited
        {
            (self.setup.searching, self.setup.searched) = (true, Some(Instant::now()));
            self.ask(Request::Find);
        }
    }

    pub(super) fn show_setup(&mut self) {
        let Some(door) = self.door() else { return };
        let view = door.global::<SetupView>();
        view.set_step(match &self.setup.address {
            _ if !self.has_no_cabinet() && self.state.is_some() => SetupStep::Games,
            Some(_) => SetupStep::Found,
            None => SetupStep::Looking,
        });
        view.set_address(self.setup.address.clone().unwrap_or_default().into());
        view.set_typed(self.setup.typed);
        view.set_systems(owner::system_names());
        view.set_system(owner::system_place(self.setup.system));
        view.set_regions(door.global::<Say>().invoke_regions());
        view.set_region(owner::region_place(self.setup.region));
        // The system's name stands below it once there is one to choose.
        let height = if self.setup.address.is_some() { 500 } else { 600 };
        let painting = Self::painting(Some(self.setup.system), 900, height);
        view.set_painting(self.pictures.get(&painting).unwrap_or_default());
        view.set_games(self.stock.games.len() as i32);
        let mut spines = Vec::new();
        for n in 0..self.stock.games.len().min(15) {
            let page = &self.stock.games[n];
            let (game, rest) = (page.game.clone(), rest_of_title(page));
            let bare = self.detail(game.system, 96, 200);
            let foot = self.pictures.get_or(game.foot.as_ref().map(|p| Cut::of(p, 96, 200)), bare);
            spines.push(Slim {
                main: game.main_title.to_uppercase().into(),
                rest: rest.into(),
                field: color(game.colors.field),
                text_color: color(game.colors.text),
                foot: foot.unwrap_or_default(),
            });
        }
        put(&view.get_spines(), spines, |m| view.set_spines(m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_address_is_not_replaced_by_a_late_search() {
        let mut setup = SetupScreen::default();
        setup.found(vec!["10.77.0.2".into()]);
        assert_eq!(setup.address.as_deref(), Some("10.77.0.2"));
        setup.found(Vec::new());
        assert_eq!(setup.address.as_deref(), Some("10.77.0.2"));
        setup.typed("10.77.0.9".into());
        setup.found(vec!["10.77.0.2".into()]);
        assert_eq!((setup.address.as_deref(), setup.typed), (Some("10.77.0.9"), true));
    }
}
