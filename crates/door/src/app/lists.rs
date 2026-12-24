//! Titles in rows, by letter and by kind: one system's, everything, or many favorites.

use super::*;
use crate::{
    KindTile, Letter, ListView, Row, SideBlock,
    flip::Flip,
    letters::{SCREENFUL, pages},
    slam::Rect,
};
use booty_library::Filter;
use std::ops::Range;

#[derive(Default)]
pub struct ListScreen {
    /// Which games the list was made for.
    set: Option<Filter>,
    members: Vec<usize>,
    pages: Vec<(String, Range<usize>)>,
    page: usize,
    rows: Vec<Flip<Option<usize>>>,
    /// The kinds are showing instead of the games.
    picking: bool,
    kinds: Vec<(String, usize)>,
}

pub fn connect(door: &Door) {
    let view = door.global::<ListView>();
    view.on_home(|| with_app(App::go_home));
    view.on_system(|| {
        with_app(|app| {
            if let Some(system) = app.list.set.as_ref().and_then(|s| s.system) {
                app.open(Screen::System(system));
            }
        });
    });
    view.on_open(|n, x, y| {
        with_app(|app| {
            if let Some(set) = app.list.set.clone() {
                app.open_shelf(set, usize::try_from(n).ok(), Some(Rect::new(x, y, 88.0, 88.0)));
            }
        });
    });
    view.on_pick_letter(|n| with_app(|app| app.turn_list_to(n as usize)));
    view.on_pick_side(|n| with_app(|app| app.side_tapped(n as usize)));
    view.on_pick_kind(|n| {
        with_app(|app| {
            let kind = app.list.kinds.get(n as usize).map(|(kind, _)| kind.clone());
            app.pick_kind(kind);
        });
    });
}

impl App {
    /// The set the open list screen is about, before a kind is chosen.
    fn list_set(&self) -> Option<Filter> {
        match (self.nav.find(Kind::List), self.nav.find(Kind::Favorites)) {
            (_, Some(_)) => Some(Filter { favorites_only: true, ..Filter::default() }),
            (Some(Screen::List(system)), _) => Some(Filter { system: *system, ..Filter::default() }),
            _ => None,
        }
    }

    fn make_list(&mut self, set: Filter) {
        let mut members = self.stock.members(&set);
        // Favorites have an order of their own, but letters need the shelf's.
        members.sort_unstable();
        let games: Vec<_> = members.iter().filter_map(|&n| self.stock.game(n)).cloned().collect();
        self.list.pages = pages(&games);
        self.list.members = members;
        self.list.page = self.list.page.min(self.list.pages.len().saturating_sub(1));
        self.list.set = Some(set);
    }

    fn rows_wanted(&self) -> Vec<Option<usize>> {
        let page = self.list.pages.get(self.list.page).map(|(_, games)| games.clone()).unwrap_or_default();
        (0..SCREENFUL).map(|n| self.list.members.get(page.start + n).copied().filter(|_| n < page.len())).collect()
    }

    /// Turns the rows over to what they should show now, in a wave from the top left.
    fn turn_rows(&mut self) {
        for (n, game) in self.rows_wanted().into_iter().enumerate() {
            let wait = (n % 8) as f32 * 0.018 + (n / 8) as f32 * 0.05;
            self.list.rows[n].turn_to(game, wait);
        }
        self.show_list();
        self.wake();
    }

    pub(super) fn turn_list_to(&mut self, page: usize) {
        self.list.page = page.min(self.list.pages.len().saturating_sub(1));
        self.turn_rows();
    }

    pub(super) fn side_tapped(&mut self, n: usize) {
        let Some(set) = self.list.set.clone() else { return };
        if set.system.is_none() {
            // Everything: the first block is all of it, the rest are the systems.
            return match n.checked_sub(1).and_then(|n| self.stock.systems.get(n)).map(|s| s.system) {
                Some(system) => {
                    self.nav.open(Screen::List(None));
                    self.open(Screen::List(Some(system)));
                }
                None => self.open(Screen::List(None)),
            };
        }
        match n {
            1 => self.open(Screen::Favorites),
            _ if self.list.picking => self.pick_kind(None),
            _ if set.genre.is_some() => self.pick_kind(None),
            _ => {
                self.list.kinds = self.stock.kinds(set.system);
                self.list.picking = true;
                self.show_list();
            }
        }
    }

    pub(super) fn pick_kind(&mut self, kind: Option<String>) {
        let Some(set) = self.list.set.clone() else { return };
        self.list.picking = false;
        self.list.page = 0;
        self.make_list(Filter { genre: kind, ..set });
        self.turn_rows();
    }

    pub(super) fn show_list(&mut self) {
        let Some(door) = self.door() else { return };
        if let Some(set) = self.list_set() {
            let made = self.list.set.clone().unwrap_or_default();
            let same = (made.system, made.favorites_only) == (set.system, set.favorites_only);
            let was_empty = self.list.set.is_none();
            if !same || was_empty {
                (self.list.page, self.list.picking) = (0, false);
                self.make_list(set);
                self.list.rows = self.rows_wanted().into_iter().map(Flip::showing).collect();
            } else {
                // The Games folder may have been looked through again.
                self.make_list(made);
                let changed = self.rows_wanted().iter().zip(&self.list.rows).any(|(game, row)| game != row.wanted());
                if changed {
                    self.list.rows = self.rows_wanted().into_iter().map(Flip::showing).collect();
                }
            }
        }
        let Some(set) = self.list.set.clone() else { return };
        let (view, say) = (door.global::<ListView>(), door.global::<Say>());
        view.set_whole(set.system.is_none());
        let shelf = self.stock.system(set.system).cloned();
        let (fill, words) = shelf.as_ref().map_or_else(
            || (plain_look(String::new()).field, plain_look(String::new()).text_color),
            |s| (color(s.colors.field), color(s.colors.text)),
        );
        view.set_fill(fill);
        let side = |label: SharedString, count: usize, fill, text_color| SideBlock {
            label,
            count: count as i32,
            fill,
            text_color,
        };
        let mut sides = Vec::new();
        if set.system.is_some() {
            let label = match &set.genre {
                Some(kind) => say.invoke_kind(kind.as_str().into()),
                None => say.invoke_all_kinds(),
            };
            let all = self.stock.members(&Filter { system: set.system, ..Filter::default() }).len();
            let count = if set.genre.is_some() { self.list.members.len() } else { all };
            sides.push(side(label, count, fill, words));
            sides.push(side(say.invoke_favorites(), self.stock.favorites.len(), step_away(fill, words, 0.22), words));
            view.set_side(if set.genre.is_some() || self.list.picking { 0 } else { -1 });
            let painting = self.detail(set.system, 200, 200);
            view.set_painting(self.pictures.get(&painting).unwrap_or_default());
        } else {
            let label = if set.favorites_only { say.invoke_favorites() } else { say.invoke_all() };
            sides.push(side(label, self.list.members.len(), fill, words));
            for s in &self.stock.systems {
                sides.push(side(s.name.to_uppercase().into(), s.games, color(s.colors.field), color(s.colors.text)));
            }
            view.set_side(0);
        }
        put(&view.get_sides(), sides, |m| view.set_sides(m));
        let letters = self.list.pages.iter().map(|(label, _)| Letter { label: label.into() }).collect();
        put(&view.get_letters(), letters, |m| view.set_letters(m));
        view.set_letter(self.list.page as i32);
        view.set_picking(self.list.picking);
        if self.list.picking {
            self.show_kinds(&view, &say, set.system);
        }
        // Where the last page ends, the shelf shows the hardware behind it.
        let used = self.rows_wanted().iter().flatten().count();
        let (column, free) = if used <= 8 { (1, 8) } else { (used / 8, 8 - used % 8) };
        let shown = used < SCREENFUL && free >= 3 && set.system.is_some();
        view.set_gap_column(if shown { column as i32 } else { -1 });
        view.set_gap_rows(free as i32);
        if shown {
            let gap = Self::painting(set.system, 540, free as u32 * screen::row() as u32);
            view.set_gap(self.pictures.get(&gap).unwrap_or_default());
        }
        self.place_rows();
    }

    fn show_kinds(&mut self, view: &ListView<'_>, say: &Say<'_>, system: Option<System>) {
        let mut tiles = Vec::new();
        let kinds = self.list.kinds.clone();
        let places = tiled(kinds.len().min(KINDS.len()), screen::tall() as usize);
        for (n, ((kind, count), [x, y, width, height])) in kinds.into_iter().zip(places).enumerate() {
            let games = self.stock.members(&Filter { system, genre: Some(kind.clone()), ..Filter::default() });
            let shown = games
                .iter()
                .copied()
                .find(|&n| stock::still(&self.stock.games[n]).is_some())
                .or(games.first().copied());
            let (fill, light) = KINDS[n];
            let words = if light { 0xffffff } else { 0x141014 };
            tiles.push(KindTile {
                x: x as f32,
                y: y as f32,
                width: width as f32,
                height: height as f32,
                name: say.invoke_kind(kind.as_str().into()),
                count: count as i32,
                fill: slint::Color::from_argb_encoded(0xff00_0000 | fill),
                text_color: slint::Color::from_argb_encoded(0xff00_0000 | words),
                still: shown.map(|n| self.gameplay(n, width, height - 87)).unwrap_or_default(),
            });
        }
        put(&view.get_kinds(), tiles, |m| view.set_kinds(m));
    }

    fn place_rows(&mut self) {
        let Some(door) = self.door() else { return };
        let mut rows = Vec::new();
        for flip in &self.list.rows {
            let Some((n, page)) = flip.shown().and_then(|n| Some((n, self.stock.games.get(n)?))) else {
                rows.push(Row { game: -1, ..Default::default() });
                continue;
            };
            let game = &page.game;
            let square = game.square.as_ref().map(|p| Cut::of(p, 88, 88));
            let system = self.stock.system(game.system).map(|s| color(s.colors.field)).unwrap_or_default();
            let row = Row {
                game: n as i32,
                main: game.main_title.to_uppercase().into(),
                rest: rest_of_title(page).into(),
                field: color(game.colors.field),
                text_color: color(game.colors.text),
                system,
                turned: flip.face(),
                picture: slint::Image::default(),
            };
            let bare = self.detail(game.system, 88, 88);
            rows.push(Row { picture: self.pictures.get_or(square, bare).unwrap_or_default(), ..row });
        }
        let view = door.global::<ListView>();
        put(&view.get_rows(), rows, |m| view.set_rows(m));
    }

    pub(super) fn list_frame(&mut self, time: Duration) -> bool {
        if !self.list.rows.iter().any(Flip::moving) {
            return false;
        }
        self.list.rows.iter_mut().for_each(|row| row.frame(time));
        self.place_rows();
        true
    }
}

/// Blocks for the kinds of games, and whether their words are white.
const KINDS: [(u32, bool); 9] = [
    (0xc81e2b, true),
    (0x1668e3, true),
    (0xffc800, false),
    (0x231c4f, true),
    (0x0a7f89, true),
    (0x19a84b, false),
    (0xbdb7f2, false),
    (0x4b2bc8, true),
    (0xff8a3c, false),
];

/// Places for so many kinds, up to three in a row, that leave no hole: left, top, width and height.
fn tiled(count: usize, tall: usize) -> Vec<[u32; 4]> {
    let share = |whole: usize, parts: usize, n: usize| whole * n / parts;
    let rows = count.div_ceil(3);
    let row = |r: usize| {
        let (top, bottom) = (share(tall, rows, r), share(tall, rows, r + 1));
        let columns = share(count, rows, r + 1) - share(count, rows, r);
        (0..columns).map(move |c| {
            let (left, right) = (share(1080, columns, c), share(1080, columns, c + 1));
            [left, top, right - left, bottom - top].map(|v| v as u32)
        })
    };
    (0..rows).flat_map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_fill_the_screen_whatever_their_number() {
        assert!(tiled(0, 800).is_empty());
        for (count, tall) in (1..=KINDS.len()).flat_map(|count| [750, 768, 800].map(|tall| (count, tall))) {
            let places = tiled(count, tall);
            assert_eq!(places.len(), count);
            assert_eq!(places.iter().map(|[.., w, h]| w * h).sum::<u32>(), 1080 * tall as u32);
            assert!(places.iter().all(|[x, y, w, h]| x + w <= 1080 && y + h <= tall as u32 && *w >= 360 && *h >= 250));
        }
    }
}
