//! The shelf: joins the books in src/shelf.rs to the games they stand for.

use super::*;
use crate::{
    BookFace, BookPlace, Lit,
    shelf::{self, Ask, Shelf, Target},
    slam::{Grow, OPEN_BOOK, Rect},
};
use booty_library::{Filter, GameKey};
use slint::private_unstable_api::re_exports::PointerEventKind;

pub struct ShelfScreen {
    open: Option<OpenShelf>,
    faces: Rc<VecModel<BookFace>>,
    places: Rc<VecModel<BookPlace>>,
    /// A cover on its way to being the open book.
    grow: Option<Grow>,
}

struct OpenShelf {
    shelf: Shelf,
    /// The games on it, as positions in the stock.
    members: Vec<usize>,
    /// Which book each row of the model shows, and whether it has its large picture.
    rows: [Option<(i64, bool)>; shelf::BOOKS],
    /// The books are still flying in.
    entering: bool,
}

pub fn connect(door: &Door) {
    door.on_shelf_touched(|kind, x, y| with_app(|app| app.shelf_touched(kind, x, y)));
}

impl ShelfScreen {
    pub fn new(door: &Door) -> Self {
        let empty = BookFace { game: -1, ..Default::default() };
        let faces = Rc::new(VecModel::from(vec![empty; shelf::BOOKS]));
        door.set_faces(faces.clone().into());
        let places = Rc::new(VecModel::from(vec![BookPlace::default(); shelf::BOOKS]));
        door.set_places(places.clone().into());
        Self { open: None, faces, places, grow: None }
    }

    pub fn open_game(&self) -> Option<usize> {
        let open = self.open.as_ref()?;
        open.members.get(open.shelf.chosen_game()?).copied()
    }

    /// The books are coming or going.
    pub fn is_flying(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.entering || open.shelf.is_away())
    }

    pub fn leave(&mut self) {
        self.grow = None;
        if let Some(open) = &mut self.open {
            open.shelf.leave();
        }
    }
}

impl App {
    /// Opens a set of games with one pulled out: `game`, a position in the stock, or else the first. With `from`, the
    /// game's picture grows from there into its place.
    pub(super) fn open_shelf(&mut self, set: Filter, game: Option<usize>, from: Option<Rect>) {
        let Some(door) = self.door() else { return };
        let members = self.stock.members(&set);
        if members.is_empty() {
            return;
        }
        let open = members.iter().position(|&n| Some(n) == game).unwrap_or(0);
        let system = self.stock.system(set.system).map(|s| s.name.as_str()).unwrap_or_default();
        door.set_shelf_system(system.into());
        door.set_shelf_games(members.len() as i32);
        let shelf = Shelf::new(members.len(), open);
        self.shelf.open = Some(OpenShelf { shelf, members, rows: Default::default(), entering: true });
        self.shelf.grow = from.map(Grow::from);
        self.place_growing();
        door.set_shelf_passing(true);
        self.open(Screen::Shelf(set));
    }

    /// The same shelf after the Games folder was looked through again.
    pub(super) fn reopen_shelf(&mut self, key: &GameKey) {
        let Some(Screen::Shelf(set)) = self.nav.find(Kind::Shelf) else { return };
        let members = self.stock.members(set);
        let open = self.stock.find(key).and_then(|n| members.iter().position(|&m| m == n)).unwrap_or(0);
        if members.is_empty() {
            self.shelf.open = None;
            return self.go_home();
        }
        let shelf = Shelf::new(members.len(), open);
        self.shelf.open = Some(OpenShelf { shelf, members, rows: Default::default(), entering: true });
    }

    /// Runs past the shelf like a slot machine and stops at a game not picked lately.
    pub(super) fn random(&mut self) {
        let games = self.stock.games.len();
        if games == 0 {
            return;
        }
        self.open_shelf(Filter::default(), Some(any_below(games)), None);
        let Some(store) = &self.store else { return };
        store.ask(
            |library| library.random(&Filter::default()),
            |picked| {
                later(move |app| {
                    let target = picked.and_then(|g| app.stock.find(&g.key));
                    if let (Some(target), Some(open)) = (target, &mut app.shelf.open) {
                        // The whole library is on this shelf, so a game's position in the stock is its place on it.
                        open.shelf.spin_to(target);
                        app.wake();
                    }
                });
            },
        );
    }

    fn shelf_touched(&mut self, kind: PointerEventKind, x: f32, y: f32) {
        let now = self.began.elapsed();
        self.touched();
        let Some(open) = self.shelf.open.as_mut().filter(|s| !s.shelf.is_away()) else { return };
        let ask = match kind {
            PointerEventKind::Down => {
                open.shelf.down(now, x, y);
                None
            }
            PointerEventKind::Move => {
                open.shelf.moved(now, x);
                None
            }
            PointerEventKind::Up => open.shelf.up(now),
            _ => {
                open.shelf.cancel();
                None
            }
        };
        let play = open.shelf.places().find(|p| p.book == open.shelf.chosen());
        let play =
            play.map_or(OPEN_BOOK, |p| Rect::new(p.x + p.width - shelf::PLAY, shelf::ROW, shelf::PLAY, screen::foot()));
        let game = |n: usize| open.members.get(n).copied();
        match ask {
            Some(Ask::Back) => return self.back(),
            Some(Ask::More(n)) => {
                if let Some(n) = game(n) {
                    return self.open_page(n);
                }
            }
            Some(Ask::Play(n)) => {
                if let Some(n) = game(n) {
                    return self.play(n, play);
                }
            }
            None => {}
        }
        if self.shelf.open.as_ref().is_some_and(|open| open.shelf.moving()) {
            self.show_shelf();
            self.wake();
        }
    }

    /// True while the shelf is moving.
    pub(super) fn shelf_frame(&mut self, time: Duration) -> bool {
        let growing = self.shelf.grow.is_some();
        if let Some(grow) = &mut self.shelf.grow {
            grow.frame(time);
            if grow.there() {
                self.shelf.grow = None;
            }
            self.place_growing();
        }
        let Some(door) = self.door() else { return false };
        let Some(open) = self.shelf.open.as_mut().filter(|s| s.shelf.moving()) else { return growing };
        open.shelf.frame(time);
        let gone = open.shelf.gone();
        let arrived = open.entering && !open.shelf.moving();
        if arrived {
            open.entering = false;
            door.set_shelf_passing(false);
        }
        if (gone || arrived) && self.stage.upper() == Kind::Shelf {
            self.stage.arrived();
            self.place_stage();
        }
        if gone {
            self.shelf.open = None;
            return true;
        }
        self.show_shelf();
        true
    }

    fn place_growing(&mut self) {
        let Some(door) = self.door() else { return };
        door.set_growing(self.shelf.grow.is_some());
        let (Some(grow), Some(game)) = (self.shelf.grow, self.shelf.open_game()) else { return };
        let rect = grow.rect();
        door.set_grow_x(rect.x);
        door.set_grow_y(rect.y);
        door.set_grow_width(rect.width);
        door.set_grow_height(rect.height);
        let still = self.first_frame(game, 800, 600);
        door.set_grow_picture(still);
    }

    /// Pictures or games changed, so every book is filled again.
    pub(super) fn redraw_shelf(&mut self) {
        if let Some(open) = &mut self.shelf.open {
            open.rows = Default::default();
        }
        self.show_shelf();
    }

    fn show_shelf(&mut self) {
        let (Some(door), Some(mut open)) = (self.door(), self.shelf.open.take()) else { return };
        let chosen = open.shelf.chosen();
        for place in open.shelf.places() {
            let row = row_of(place.book);
            // Large pictures only for the open book and the two beside it.
            let large = (place.book - chosen).abs() <= 1 || place.open > 0.3;
            if open.rows[row] != Some((place.book, large)) {
                open.rows[row] = Some((place.book, large));
                let game = open.shelf.game(place.book).and_then(|n| open.members.get(n).copied());
                let face = self.book_face(game, large);
                if self.shelf.faces.row_data(row).as_ref() != Some(&face) {
                    self.shelf.faces.set_row_data(row, face);
                }
            }
            let place = BookPlace { x: place.x, width: place.width, open: place.open };
            if self.shelf.places.row_data(row).as_ref() != Some(&place) {
                self.shelf.places.set_row_data(row, place);
            }
        }
        let (lit, book) = match open.shelf.pressed() {
            None => (Lit::None, None),
            Some(Target::Back) => (Lit::Back, None),
            Some(Target::Book(book)) => (Lit::Book, Some(book)),
            Some(Target::Play) => (Lit::Play, Some(chosen)),
            Some(Target::More) => (Lit::More, Some(chosen)),
        };
        door.set_lit(lit);
        door.set_lit_book(book.map_or(-1, |b| row_of(b) as i32));
        door.set_back_x(open.shelf.back_x());
        self.shelf.open = Some(open);
    }

    fn book_face(&mut self, game: Option<usize>, large: bool) -> BookFace {
        let Some((n, page)) = game.and_then(|n| Some((n, self.stock.games.get(n)?))) else {
            return BookFace { game: -1, ..Default::default() };
        };
        let (game, rest) = (page.game.clone(), rest_of_title(page));
        // A game with no art stands on a detail of its own system, and shows the whole system when open.
        let bare = self.detail(game.system, 96, 200);
        let foot = self.pictures.get_or(game.foot.as_ref().map(|p| Cut::of(p, 96, 200)), bare);
        let still = if large { self.first_frame(n, 800, 600) } else { slint::Image::default() };
        let maker = walls::maker(&game);
        BookFace {
            needs: self.lacking(n),
            game: n as i32,
            main_caps: game.main_title.to_uppercase().into(),
            rest_caps: rest.to_uppercase().into(),
            main: game.main_title.into(),
            rest: rest.into(),
            maker: maker.into(),
            year: game.year.unwrap_or_default().into(),
            field: color(game.colors.field),
            text_color: color(game.colors.text),
            accent: color(game.colors.accent),
            accent_text: color(game.colors.accent_text),
            foot: foot.unwrap_or_default(),
            still,
        }
    }

    pub(super) fn shelf_reel(&self) -> Option<Reel> {
        let open = self.shelf.open.as_ref()?;
        if !open.shelf.arrived() {
            return None;
        }
        self.shelf.open_game().map(|n| Reel::one(n, 800, 600))
    }
}

/// Rows stay with their books while the shelf moves, so nothing on them is laid out again.
fn row_of(book: i64) -> usize {
    book.rem_euclid(shelf::BOOKS as i64) as usize
}
