//! The wall of covers for a library that fits on one, and favorites beside the same rail.

use super::*;
use crate::{Cover, FavoritesView, RailBlock, Spine, WallView, flip::Flip, slam::Rect};
use booty_library::Filter;

/// More favorites than this would be spines too narrow for a finger.
pub const MOST_SPINES: usize = 16;

#[derive(Default)]
pub struct WallScreen {
    /// The system the wall is turned to, or all of them.
    system: Option<System>,
    /// Face up or face down, one for each game.
    covers: Vec<Flip<bool>>,
}

pub fn connect(door: &Door) {
    let view = door.global::<WallView>();
    view.on_home(|| with_app(App::go_home));
    view.on_filter(|n| with_app(|app| app.rail_tapped(n as usize)));
    view.on_open(|n, x, y, width, height| {
        with_app(|app| {
            let set = Filter { system: app.wall.system, ..Filter::default() };
            app.open_shelf(set, usize::try_from(n).ok(), Some(Rect::new(x, y, width, height)));
        });
    });
    let view = door.global::<FavoritesView>();
    view.on_open(|n| {
        with_app(|app| {
            let set = Filter { favorites_only: true, ..Filter::default() };
            app.open_shelf(set, usize::try_from(n).ok(), None);
        });
    });
    view.on_more(|| {
        with_app(|app| {
            if let Some(&n) = app.stock.favorites.first() {
                app.open_page(n);
            }
        });
    });
    view.on_play(|| {
        with_app(|app| {
            if let Some(&n) = app.stock.favorites.first() {
                app.play(n, Rect::new(700.0, 600.0, 300.0, screen::foot()));
            }
        });
    });
}

impl App {
    /// The rail: everything, each system, favorites.
    fn rail_tapped(&mut self, n: usize) {
        let system = n.checked_sub(1).and_then(|n| self.stock.systems.get(n)).map(|s| s.system);
        if n > self.stock.systems.len() {
            return self.open(Screen::Favorites);
        }
        if !self.stock.is_small() {
            return self.open(Screen::List(system));
        }
        self.wall.system = system;
        for (n, cover) in self.wall.covers.iter_mut().enumerate() {
            let up = system.is_none() || self.stock.game(n).is_some_and(|g| g.system == system);
            cover.turn_to(up, (n % 5 + n / 5) as f32 * 0.035);
        }
        if self.stage.now() != Kind::Wall {
            // Favorites lies over the wall, so leaving it uncovers the wall.
            self.nav.back();
            self.open(Screen::Wall);
        }
        self.show_wall();
        self.wake();
    }

    fn show_rail(&mut self, chosen: usize) {
        let Some(door) = self.door() else { return };
        let (view, say) = (door.global::<WallView>(), door.global::<Say>());
        let block = |label: SharedString, count: usize| RailBlock { label, count: count as i32 };
        let mut rail = vec![block(say.invoke_all(), self.stock.games.len())];
        rail.extend(self.stock.systems.iter().map(|s| block(s.name.as_str().into(), s.games)));
        rail.push(block(say.invoke_favorites(), self.stock.favorites.len()));
        put(&view.get_rail(), rail, |m| view.set_rail(m));
        view.set_chosen(chosen as i32);
    }

    pub(super) fn show_wall(&mut self) {
        let chosen = self.wall.system.and_then(|s| self.stock.systems.iter().position(|shelf| shelf.system == s));
        if self.stage.now() == Kind::Wall {
            self.show_rail(chosen.map_or(0, |n| n + 1));
        }
        if self.wall.covers.len() != self.stock.games.len() {
            self.wall.system = None;
            self.wall.covers = vec![Flip::showing(true); self.stock.games.len()];
        }
        self.place_covers();
    }

    fn place_covers(&mut self) {
        let Some(door) = self.door() else { return };
        let mut covers = Vec::new();
        for n in 0..self.wall.covers.len().min(15) {
            let Some(game) = self.stock.game(n) else { continue };
            let (title, colors) = (game.main_title.clone(), game.colors);
            let picture = game.cover.as_ref().map(|c| Cut::of(c, 200, 267));
            let flip = &self.wall.covers[n];
            covers.push(Cover {
                game: n as i32,
                title: title.into(),
                field: color(colors.field),
                text_color: color(colors.text),
                turned: if *flip.shown() { flip.face() } else { -flip.face() },
                picture: picture.and_then(|cut| self.pictures.get(&cut)).unwrap_or_default(),
            });
        }
        let view = door.global::<WallView>();
        put(&view.get_covers(), covers, |m| view.set_covers(m));
    }

    pub(super) fn wall_frame(&mut self, time: Duration) -> bool {
        if !self.wall.covers.iter().any(Flip::moving) {
            return false;
        }
        self.wall.covers.iter_mut().for_each(|cover| cover.frame(time));
        self.place_covers();
        true
    }

    pub(super) fn show_favorites(&mut self) {
        let Some(door) = self.door() else { return };
        self.show_rail(self.stock.systems.len() + 1);
        let favorites = self.stock.favorites.clone();
        let width = 1000 / favorites.len().max(1) as u32;
        let mut spines = Vec::new();
        for &n in &favorites {
            let Some(page) = self.stock.games.get(n) else { continue };
            let (name, colors) = (page.game.main_title.clone(), page.game.colors);
            let foot = page.game.foot.as_ref().map(|p| Cut::of(p, width.max(60), screen::tall() as u32 - 400));
            let bare = self.detail(page.game.system, width.max(60), screen::tall() as u32 - 400);
            let mut lines = self.ink.name_lines(&name).into_iter();
            spines.push(Spine {
                game: n as i32,
                first: lines.next().unwrap_or_default().into(),
                second: lines.next().unwrap_or_default().into(),
                field: color(colors.field),
                text_color: color(colors.text),
                picture: self.pictures.get_or(foot, bare).unwrap_or_default(),
            });
        }
        let view = door.global::<FavoritesView>();
        if let [n] = favorites[..] {
            let game = &self.stock.games[n].game;
            view.set_main(game.main_title.to_uppercase().into());
            view.set_facts(maker_and_year(&door.global::<Say>(), game));
            view.set_needs(self.lacking(n));
            view.set_look(self.look(n));
            view.set_still(self.first_frame(n, 800, 600));
            let system = self.stock.game(n).and_then(|g| g.system);
            let foot = self.stock.game(n).and_then(|g| g.foot.as_ref()).map(|p| Cut::of(p, 200, 600));
            let bare = self.detail(system, 200, 600);
            view.set_cover(self.pictures.get_or(foot, bare).unwrap_or_default());
        }
        put(&view.get_spines(), spines, |m| view.set_spines(m));
    }
}

pub fn maker_and_year(say: &Say<'_>, game: &booty_library::Game) -> SharedString {
    say.invoke_maker_and_year(maker(game).into(), game.year.unwrap_or_default().into())
}

/// Who made it. Capcom's own numbered studios mean nothing to a player.
pub fn maker(game: &booty_library::Game) -> String {
    game.developer.as_deref().unwrap_or_default().replace(" Production Studio 1", "")
}
