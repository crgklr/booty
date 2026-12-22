//! For taking pictures: opens any screen at once. `BOOTY_DEV_SCREEN` holds the screen and what it shows:
//!
//! `home[:naomi]` `system:naomi` `list:all[:PAGE]` `list:naomi[:PAGE]` `kinds:naomi` `kind:naomi:Fighting` `wall[:naomi]`
//! `favorites` `shelf:all:146` `page:146` `options:146` `options:146:2` `replace:114` `cabinet` `cancel` `settings:0` `pick` `address`
//! `name` `shutdown` `idle` `setup`

use super::*;
use crate::dev::Jump;
use booty_library::{Filter, GameKey};

fn system(name: &str) -> Option<System> {
    Some(match name {
        "naomi" => System::Naomi,
        "naomi2" => System::Naomi2,
        "triforce" => System::Triforce,
        "chihiro" => System::Chihiro,
        "atomiswave" => System::Atomiswave,
        _ => return None,
    })
}

impl App {
    pub(super) fn jump(&mut self) {
        let Some(jump) = self.jump.clone() else { return };
        if matches!(jump, Jump::Splash(_)) {
            return;
        }
        self.nav.open(Screen::Home);
        self.stage.cut(self.kind());
        if let Some(door) = self.door() {
            door.set_splash_shown(matches!(jump, Jump::Arriving(_)));
        }
        self.arrive();
        if let Jump::Open(parts) = jump {
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            self.jump_to(&parts);
        }
    }

    fn jump_to(&mut self, parts: &[&str]) {
        let word = parts.get(1).copied().unwrap_or_default();
        let number = |at: usize| parts.get(at).and_then(|p| p.parse::<i64>().ok());
        let game = |at: usize| number(at).and_then(|id| self.stock.find(&GameKey::Catalog(id)));
        match parts[0] {
            "home" => {
                if let Some(n) = self.stock.systems.iter().position(|s| Some(s.system) == system(word)) {
                    self.pull(n);
                }
            }
            "system" => self.open(Screen::System(system(word).unwrap_or(System::Naomi))),
            "list" | "kinds" | "kind" => {
                self.open(Screen::List(system(word)));
                self.jump_in_list(parts);
            }
            "wall" => {
                self.open(Screen::Wall);
                let at = self.stock.systems.iter().position(|s| Some(s.system) == system(word));
                if let (Some(door), Some(at)) = (self.door(), at) {
                    slint::Timer::single_shot(Duration::from_millis(100), move || {
                        door.global::<crate::WallView>().invoke_filter(at as i32 + 1);
                    });
                }
            }
            "favorites" => self.open(Screen::Favorites),
            "shelf" => self.open_shelf(Filter { system: system(word), ..Filter::default() }, game(2), None),
            "page" | "options" => {
                if let Some(n) = game(1) {
                    self.open_page(n);
                }
                if let (Some(door), "options") = (self.door(), parts[0]) {
                    let sheet = number(2).unwrap_or(1);
                    slint::Timer::single_shot(Duration::from_millis(100), move || {
                        (0..sheet).for_each(|_| door.global::<crate::PageView>().invoke_turn());
                    });
                }
            }
            "replace" => {
                if let Some(n) = game(1) {
                    self.play(n, slam::OPEN_BOOK);
                }
            }
            "cabinet" => self.open(Screen::Cabinet),
            "cancel" => {
                self.nav.open(Screen::Cabinet);
                self.open(Screen::Cancel);
            }
            "settings" => {
                self.open(Screen::Settings);
                if let Some(door) = self.door() {
                    let page = number(1).unwrap_or(0) as i32;
                    slint::Timer::single_shot(Duration::from_millis(100), move || {
                        door.global::<crate::SettingsView>().invoke_turn_to(page);
                    });
                }
            }
            "pick" => self.open(Screen::Pick),
            "address" => self.type_address(),
            "name" => self.type_name(),
            "shutdown" => self.open(Screen::ShutDown),
            "idle" => {
                self.rest_for(Duration::from_secs(100));
                self.open_idle();
            }
            "setup" => self.open(Screen::Setup),
            other => log::error!("no screen called {other}"),
        }
    }

    fn jump_in_list(&mut self, parts: &[&str]) {
        match (parts[0], parts.get(2)) {
            ("kinds", _) => self.side_tapped(0),
            ("kind", Some(kind)) => self.pick_kind(Some((*kind).into())),
            (_, Some(page)) => self.turn_list_to(page.parse().unwrap_or(0)),
            _ => {}
        }
    }
}
