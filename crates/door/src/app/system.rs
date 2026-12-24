//! A system's own page: Craig's painting, and a few of its games playing in a row.

use super::*;
use crate::{Pick, SystemView};

/// Games in the row. One of them is open.
const PICKS: usize = 5;
const ROW: f32 = 700.0;
/// Width of the open one, at 4:3.
fn open_width() -> f32 {
    (screen::foot() * 1.34).round()
}

#[derive(Default)]
pub struct SystemScreen {
    system: Option<System>,
    picks: Vec<usize>,
    open: usize,
    has_clips: bool,
}

pub fn connect(door: &Door) {
    let view = door.global::<SystemView>();
    view.on_home(|| with_app(App::go_home));
    view.on_pick(|n| {
        with_app(|app| {
            if let Some(system) = app.system.system {
                app.open_shelf(system_set(system), usize::try_from(n).ok(), None);
            }
        });
    });
    view.on_all(|| {
        with_app(|app| {
            if let Some(system) = app.system.system {
                app.open(Screen::List(Some(system)));
            }
        });
    });
}

pub fn system_set(system: System) -> booty_library::Filter {
    booty_library::Filter { system: Some(system), ..Default::default() }
}

impl App {
    pub(super) fn show_system(&mut self) {
        let (Some(door), &Screen::System(system)) = (self.door(), self.system_screen()) else { return };
        let Some(shelf) = self.stock.system(Some(system)).cloned() else { return };
        if self.system.system != Some(system) {
            let (games, has_clips) = self.to_watch(Some(system));
            let spread = PICKS.min(games.len());
            // Spread over the alphabet, starting somewhere else each time.
            let start = any_below(games.len().max(1));
            let picks = (0..spread).map(|n| games[(start + n * games.len() / spread) % games.len()]).collect();
            self.system = SystemScreen { system: Some(system), picks, open: 0, has_clips };
        }
        let closed = (ROW - open_width()) / (self.system.picks.len().max(2) - 1) as f32;
        let mut picks = Vec::new();
        for n in self.system.picks.clone() {
            let game = self.stock.game(n);
            let foot =
                game.and_then(|g| g.foot.as_ref()).map(|p| Cut::of(p, closed.ceil() as u32, screen::foot() as u32));
            let bare = self.detail(Some(system), closed.ceil() as u32, screen::foot() as u32);
            let foot = self.pictures.get_or(foot, bare).unwrap_or_default();
            picks.push(Pick {
                game: n as i32,
                foot,
                still: self.first_frame(n, open_width() as u32, screen::foot() as u32),
            });
        }
        let view = door.global::<SystemView>();
        view.set_name(shelf.name.to_uppercase().into());
        view.set_fill(color(shelf.colors.field));
        view.set_text_color(color(shelf.colors.text));
        view.set_accent(color(shelf.colors.accent));
        view.set_accent_text(color(shelf.colors.accent_text));
        let painting = self.pictures.get(&Self::painting(Some(system), 900, 600));
        view.set_painting(painting.unwrap_or_default());
        let years = shelf.years.map(|(first, last)| door.global::<Say>().invoke_years(first.into(), last.into()));
        view.set_years(years.unwrap_or_default());
        let about = page::sentences(&self.ink, shelf.description.as_deref().unwrap_or_default(), 332.0, 11);
        view.set_about(lines(about));
        view.set_games(shelf.games as i32);
        put(&view.get_picks(), picks, |picks| view.set_picks(picks));
        view.set_open(self.system.open as i32);
        view.set_closed_width(closed);
    }

    /// The system page stays filled while another screen slides over it.
    fn system_screen(&self) -> &Screen {
        self.nav.find(Kind::System).unwrap_or(&Screen::Home)
    }

    /// The clip of this game has begun, so its block opens.
    pub(super) fn system_to(&mut self, game: usize) {
        if let (Some(door), Some(at)) = (self.door(), self.system.picks.iter().position(|&n| n == game)) {
            self.system.open = at;
            door.global::<SystemView>().set_open(at as i32);
        }
    }

    pub(super) fn system_reel(&self) -> Option<Reel> {
        let games = if self.system.has_clips { self.system.picks.clone() } else { Vec::new() };
        Some(Reel { games, at: self.system.open, width: open_width() as u32, height: screen::foot() as u32 })
    }
}
