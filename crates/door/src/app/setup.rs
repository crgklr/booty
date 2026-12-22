//! The first start: finding the cabinet, then showing the games that were found.

use super::*;
use crate::{SetupStep, SetupView, Slim};
use booty_proto::{Now, Region, Request};

/// Between one search and the next.
const LOOK_AGAIN: Duration = Duration::from_secs(3);
const DONE: &str = "1";

#[derive(Default)]
pub struct SetupScreen {
    searching: bool,
    searched: Option<Instant>,
    address: Option<String>,
    /// What the new cabinet is set to.
    pub region: Region,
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
    fn has_no_cabinet(&self) -> bool {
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
        self.setup.searching = false;
        self.checked();
        self.setup.address = addresses.into_iter().next().or(self.setup.address.take());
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
        view.set_regions(door.global::<Say>().invoke_regions());
        view.set_region(owner::region_place(self.setup.region));
        let painting = Self::painting(Some(System::Naomi), 900, 600);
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
