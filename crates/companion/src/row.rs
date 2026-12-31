//! Where every spine stands, and how the shelf moves. Widths are on springs and the places follow from them, so
//! spines always touch, whatever else is going on.

use crate::zone::{Look, Outline};
use booty_outfit::GameKey;
use booty_ui::motion::{Feel, Spring};

/// A spine is never wider, however few there are, nor too narrow to read. After that the shelf scrolls.
const WIDEST: f32 = 118.0;
const NARROWEST: f32 = 56.0;
/// They may stand closer if that keeps all of them in sight, and closer still beside the open game.
const CLOSE: f32 = 42.0;
const PRESSED: f32 = 36.0;
/// The open game: gameplay at 4:3 over a block of words, for the shelf's height.
const OPEN: f32 = 0.967;
const PUSH: Feel = Feel { speed: 17.0, damping: 0.78 };
const SLIDE: Feel = Feel { speed: 15.0, damping: 1.0 };
const FLY: Feel = Feel { speed: 13.0, damping: 1.0 };
const FLASH: f32 = 0.22;
/// A game that is removed falls out of the shelf. It aims lower than that, so that it is still fast when it is out.
const FALL: Feel = Feel { speed: 13.0, damping: 1.0 };
const BELOW: f32 = 1.15;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub x: f32,
    pub width: f32,
    /// The same width before it was fitted to whole pixels. Lettering goes by this one: it changes evenly.
    pub exact: f32,
    pub open: f32,
    pub flash: f32,
    /// How far it has fallen out of the shelf, from 0 to 1.
    pub fall: f32,
    /// A game on its way from where it was copied to its own place: where it is drawn meanwhile.
    pub flight: Option<Flight>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    pub x: f32,
    pub width: f32,
    /// How far it is lifted out of the shelf: 0 as it leaves and as it lands, 1 halfway.
    pub lift: f32,
}

/// What the drop zone is drawn from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub x: f32,
    pub width: f32,
    pub exact: f32,
    /// The words are laid out for this width, and stay so. It changes once, halfway from one size to another.
    pub words_for: f32,
    pub words_look: Look,
    pub look: Look,
    /// From one dash to the next, along the top and down the sides.
    pub across: f32,
    pub down: f32,
}

struct Item {
    key: GameKey,
    width: Spring,
    open: Spring,
    flash: f32,
    fly: Option<Fly>,
    /// It stands where it was copied, after all the others, until its art is there.
    held: bool,
    /// Another stood before it, and flew away or was removed: that place closes.
    gap: Spring,
    fall: Spring,
}

/// From where it was copied, with the width it had there, to its place: `way` goes from 0 to 1.
struct Fly {
    from: f32,
    width: f32,
    way: Spring,
}

impl Item {
    fn falls(&self) -> bool {
        self.fall.target > 0.0
    }
}

pub struct Row {
    items: Vec<Item>,
    /// The game being copied and those after it stand at the end.
    coming: Vec<Spring>,
    /// The one that has just been copied closes here, as the game opens in its own place. So does the last of the games
    /// when it is removed.
    leaving: Spring,
    /// The drop zone: the rest of the shelf, and never less than `zone`.
    room: Spring,
    zone: f32,
    outline: Outline,
    /// Where the drop zone's present change of width began.
    room_from: f32,
    words_for: f32,
    /// How wide the open game is once it is open. A notice that comes makes it smaller, so that all of it can be seen.
    full: Spring,
    /// The height that is left while a notice is there.
    tall: f32,
    /// Files are over the window.
    dropping: bool,
    scroll: Spring,
    width: f32,
    height: f32,
    open: Option<usize>,
    landed: bool,
    /// One of `coming` became a game where it stands, and has not been counted since.
    turned: bool,
}

impl Default for Row {
    fn default() -> Self {
        let still = Spring::resting(0.0);
        Self {
            items: Vec::new(),
            coming: Vec::new(),
            leaving: still,
            room: still,
            zone: 0.0,
            outline: Outline::default(),
            room_from: 0.0,
            words_for: 0.0,
            full: still,
            tall: 0.0,
            dropping: false,
            scroll: still,
            width: 0.0,
            height: 0.0,
            open: None,
            landed: false,
            turned: false,
        }
    }
}

impl Row {
    /// Takes in what is on the SD card now. A game that is `new` turns white as after a hit. The last `held` of them wait
    /// where they were copied. The others fly from there to their places, or grow in. Where one is gone, the gap closes.
    pub fn set(&mut self, keys: &[&GameKey], held: usize, new: bool) {
        let open = self.open.and_then(|n| self.items.get(n)).map(|item| item.key.clone());
        let mut edge = -self.scroll.at;
        let mut before: Vec<(f32, Item)> = Vec::new();
        let mut hole = 0.0;
        for mut item in std::mem::take(&mut self.items) {
            if !keys.contains(&&item.key) {
                hole += item.gap.at.max(0.0) + item.width.at.max(0.0);
                continue;
            }
            item.gap.at += std::mem::take(&mut hole);
            let x = edge + item.gap.at.max(0.0);
            edge = x + item.width.at.max(0.0);
            before.push((x, item));
        }
        self.leaving.at += hole;
        let copied = self.coming.first().filter(|_| new).map(|first| (edge + self.leaving.at.max(0.0), *first));
        let fly = |from: f32, width: f32| Fly { from, width, way: Spring { target: 1.0, ..Spring::resting(0.0) } };
        let still = Spring::resting(0.0);
        for (n, key) in keys.iter().enumerate() {
            let held = n + held >= keys.len();
            let was = before.iter().position(|(_, item)| item.key == **key);
            let item = match was {
                Some(n) if new && before[n].1.held && !held => {
                    let (x, item) = before.remove(n);
                    // What it leaves behind closes in front of the next one.
                    let (width, gap) = (item.width.at.max(0.0), item.gap.at.max(0.0));
                    let hole = before[n..].iter_mut().find(|(_, next)| next.held).map(|(_, next)| &mut next.gap);
                    hole.unwrap_or(&mut self.leaving).at += width + gap;
                    Item { width: still, flash: 1.0, fly: Some(fly(x, width)), held, gap: still, ..item }
                }
                Some(n) => Item { held, ..before.remove(n).1 },
                None => {
                    let mut item = Item {
                        key: (*key).clone(),
                        width: still,
                        open: still,
                        flash: if new { 1.0 } else { 0.0 },
                        fly: None,
                        held,
                        gap: still,
                        fall: still,
                    };
                    match copied {
                        Some((_, first)) if held && !self.turned => {
                            (item.width, item.gap) = (first, std::mem::replace(&mut self.leaving, still));
                            self.coming.remove(0);
                            self.turned = true;
                        }
                        Some((x, first)) if !held => item.fly = Some(fly(x, first.at)),
                        _ => {}
                    }
                    item
                }
            };
            self.items.push(item);
        }
        self.open = open.and_then(|key| self.items.iter().position(|item| item.key == key));
        self.aim();
        if !new {
            self.rest();
        }
    }

    /// These games fall out of the shelf. One that did, and is not among them any more, comes back up.
    pub fn fall(&mut self, gone: impl Fn(&GameKey) -> bool) {
        for item in &mut self.items {
            item.fall.target = if gone(&item.key) { BELOW } else { 0.0 };
        }
        if self.open.is_some_and(|n| self.items[n].falls()) {
            self.set_open(None);
        }
    }

    /// Nothing of this game can be seen any more.
    pub fn has_fallen(&self, key: &GameKey) -> bool {
        !self.items.iter().any(|item| item.key == *key && item.fall.at < 1.0)
    }

    /// Whether any of this game can be seen open.
    pub fn is_open(&self, key: &GameKey) -> bool {
        self.items.iter().any(|item| item.key == *key && (item.open.target > 0.0 || item.open.at > 0.01))
    }

    /// How many wait where they were copied.
    pub fn held(&self) -> usize {
        self.items.iter().filter(|item| item.held).count()
    }

    /// A game is on its way to its place.
    pub fn flies(&self) -> bool {
        self.items.iter().any(|item| item.fly.is_some())
    }

    /// So many games are still on their way. The first of them is kept in sight.
    pub fn coming(&mut self, many: usize) {
        if !std::mem::take(&mut self.turned) && self.coming.len() == many {
            return;
        }
        if many < self.coming.len() {
            self.leaving = self.coming[0];
            self.coming.drain(..self.coming.len() - many);
        }
        self.coming.resize(many, Spring::resting(0.0));
        self.aim();
        if let Some(first) = self.coming.first() {
            let left: f32 = self.items.iter().map(|item| item.width.target).sum();
            let right = left + first.target;
            let space = self.width - self.room.target;
            self.scroll.target = self.scroll.target.clamp((right - space).max(0.0).min(left), left);
        }
    }

    pub fn dropping(&mut self, yes: bool) {
        self.dropping = yes;
        if yes {
            self.open = None;
        }
        self.aim();
    }

    /// The window has another size. Nothing swings: it is the person's hand that moves it. `tall` is the height that a
    /// notice leaves, and if only that is new, it slides. `zone` is the width of the keys below the drop zone.
    pub fn size(&mut self, width: f32, height: f32, tall: f32, zone: f32) {
        let first = self.width == 0.0;
        self.tall = tall;
        if (self.width, self.height) == (width, height) {
            return self.aim();
        }
        (self.width, self.height) = (width, height);
        if !first {
            self.outline.hold();
        }
        self.zone = zone;
        self.aim();
        self.rest();
        if first {
            self.outline.rest();
        }
    }

    /// Whether a copied game came to its place since this was asked last.
    pub fn landed(&mut self) -> bool {
        std::mem::take(&mut self.landed)
    }

    pub fn open(&self) -> Option<usize> {
        self.open
    }

    /// The mouse is here. What it is over is decided by where things are going, not by where they are on the way.
    pub fn point(&mut self, x: f32) {
        if self.dropping {
            return;
        }
        let mut edge = -self.scroll.target;
        let mut over = None;
        let x = if x < self.width - self.room.target { x } else { f32::INFINITY };
        for (n, item) in self.items.iter().enumerate() {
            if (edge..edge + item.width.target).contains(&x) {
                over = Some(n);
            }
            edge += item.width.target;
        }
        self.set_open(over);
    }

    pub fn leave(&mut self) {
        self.set_open(None);
    }

    pub fn step(&mut self, by: isize) {
        let last = self.items.len().checked_sub(1);
        let to = match self.open {
            Some(n) => n.saturating_add_signed(by),
            None if by > 0 => 0,
            None => usize::MAX,
        };
        self.set_open(last.map(|last| to.min(last)));
    }

    pub fn turn(&mut self, by: f32) {
        self.scroll.target = (self.scroll.target - by).clamp(0.0, self.beyond());
    }

    fn set_open(&mut self, open: Option<usize>) {
        let open = open.filter(|&n| !self.items[n].falls());
        if open == self.open {
            return;
        }
        self.open = open;
        self.aim();
        // The open game is always whole.
        if let Some(n) = open {
            let left: f32 = self.items[..n].iter().map(|item| item.width.target).sum();
            let right = left + self.items[n].width.target;
            let space = self.width - self.room.target;
            self.scroll.target = self.scroll.target.clamp((right - space).max(0.0).min(left), left);
        }
    }

    /// Sets where everything is going.
    fn aim(&mut self) {
        let standing = self.items.len() + self.coming.len();
        // With files over the window the drop zone comes toward them.
        let zone = if self.dropping { self.zone.max(self.width * 0.34) } else { self.zone };
        let space = self.width - zone;
        let open = if self.open.is_some() { (self.tall * OPEN).min(space * 0.6) } else { 0.0 };
        if self.open.is_some() {
            let seen = self.items.iter().any(|item| item.open.at > 0.01);
            self.full = if seen { Spring { target: open, ..self.full } } else { Spring::resting(open) };
        }
        let closed = standing - usize::from(self.open.is_some());
        let whole = (self.width - self.zone) / standing.max(1) as f32;
        // A shelf that almost reaches the last column goes all the way, so that no edge just misses the one below it.
        let reach = |each: f32, whole: f32, many: usize| {
            if (whole - each) * many as f32 <= self.zone * 0.5 { each.max(whole) } else { each }
        };
        let calm = whole.max(if whole >= CLOSE { CLOSE } else { NARROWEST }).min(WIDEST);
        let calm = reach(calm, whole, standing);
        let pressed = (space - open) / closed.max(1) as f32;
        let each = if pressed >= PRESSED { reach(pressed.min(calm), pressed, closed) } else { calm };
        for (n, item) in self.items.iter_mut().enumerate() {
            let is_open = self.open == Some(n);
            item.width.target = if is_open { open } else { each };
            item.open.target = if is_open { 1.0 } else { 0.0 };
        }
        self.coming.iter_mut().for_each(|spring| spring.target = each);
        self.leaving.target = 0.0;
        let room = (self.width - open - each * closed as f32).max(zone);
        if room != self.room.target {
            self.room.target = room;
            self.room_from = self.room.at;
        }
        self.outline.aim(self.width - (self.width - room).round(), self.tall);
        self.scroll.target = self.scroll.target.clamp(0.0, self.beyond());
    }

    fn beyond(&self) -> f32 {
        let all: f32 = self.items.iter().map(|item| item.width.target).sum();
        let coming: f32 = self.coming.iter().map(|spring| spring.target).sum();
        (all + coming + self.room.target - self.width).max(0.0)
    }

    fn rest(&mut self) {
        for spring in self.items.iter_mut().flat_map(|item| [&mut item.width, &mut item.open, &mut item.fall]) {
            *spring = Spring::resting(spring.target);
        }
        for item in &mut self.items {
            self.landed |= item.fly.take().is_some();
            item.gap = Spring::resting(0.0);
        }
        for spring in
            self.coming.iter_mut().chain([&mut self.leaving, &mut self.room, &mut self.scroll, &mut self.full])
        {
            *spring = Spring::resting(spring.target);
        }
        self.words_for = self.room.target;
    }

    pub fn tick(&mut self, dt: f32) {
        for item in &mut self.items {
            item.width.step(dt, PUSH);
            item.gap.step(dt, PUSH);
            item.open.step(dt, Feel { damping: 1.0, ..PUSH });
            item.fall.step(dt, FALL);
            item.flash = (item.flash - dt / FLASH).max(0.0);
            if let Some(fly) = &mut item.fly {
                fly.way.step(dt, FLY);
                // Opened on the way, it is there at once.
                if fly.way.settle(0.004) || item.open.at > 0.01 {
                    self.landed = true;
                    item.fly = None;
                }
            }
        }
        self.coming.iter_mut().chain([&mut self.leaving]).for_each(|spring| spring.step(dt, PUSH));
        self.room.step(dt, PUSH);
        self.scroll.step(dt, SLIDE);
        self.full.step(dt, SLIDE);
        self.outline.tick(dt, PUSH);
        if (self.room.at - self.room.target).abs() <= (self.room_from - self.room.target).abs() / 2.0 {
            self.words_for = self.room.target;
        }
    }

    /// Whether everything has come to rest.
    pub fn settle(&mut self) -> bool {
        let mut still = true;
        for item in &mut self.items {
            still &= item.width.settle(0.3) & item.open.settle(0.004) & (item.flash == 0.0) & item.fly.is_none();
            still &= item.gap.settle(0.3) & item.fall.settle(0.004);
        }
        for spring in self.coming.iter_mut().chain([&mut self.leaving]) {
            still &= spring.settle(0.3);
        }
        still & self.room.settle(0.3) & self.scroll.settle(0.3) & self.full.settle(0.3) & self.outline.settle()
    }

    /// The games in order, then the one leaving and those on their way, and the drop zone. On whole pixels, so no seam ever shows.
    pub fn places(&self) -> (Vec<Place>, Vec<Place>, Zone) {
        let mut edge = -self.scroll.at;
        let mut place = |gap: f32, width: f32, fly: Option<&Fly>| {
            edge += gap.max(0.0);
            let x = edge.round();
            edge += width.max(0.0);
            let flight = fly.map(|fly| {
                let way = fly.way.at.clamp(0.0, 1.0);
                let between = |from: f32, to: f32| from + (to - from) * way;
                Flight {
                    x: between(fly.from, x).round(),
                    width: between(fly.width, width.max(0.0)),
                    lift: 4.0 * way * (1.0 - way),
                }
            });
            Place { x, width: edge.round() - x, exact: width.max(0.0), open: 0.0, flash: 0.0, fall: 0.0, flight }
        };
        let games: Vec<Place> = (self.items.iter())
            .map(|item| Place {
                open: item.open.at.clamp(0.0, 1.0),
                flash: item.flash,
                fall: item.fall.at.clamp(0.0, 1.0),
                ..place(item.gap.at, item.width.at, item.fly.as_ref())
            })
            .collect();
        let coming =
            [&self.leaving].into_iter().chain(&self.coming).map(|spring| place(0.0, spring.at, None)).collect();
        // It stands at the end of the shelf, over the games that are scrolled out of sight, and never leaves a gap.
        let exact = (self.width - self.room.at).min(edge).max(0.0);
        let x = exact.round();
        let (look, across, down) = self.outline.at(self.width - exact);
        let zone = Zone {
            x,
            width: self.width - x,
            exact: self.width - exact,
            words_for: self.words_for,
            words_look: self.outline.resting(self.words_for),
            look,
            across,
            down,
        };
        (games, coming, zone)
    }

    pub fn full(&self) -> f32 {
        self.full.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(n: i64) -> Vec<GameKey> {
        (0..n).map(GameKey::Catalog).collect()
    }

    fn row(n: i64) -> Row {
        let mut row = Row::default();
        row.size(1104.0, 600.0, 600.0, 216.0);
        row.set(&keys(n).iter().collect::<Vec<_>>(), 0, false);
        row
    }

    fn run(row: &mut Row) {
        for _ in 0..2000 {
            row.tick(1.0 / 240.0);
        }
        assert!(row.settle());
    }

    /// Where the last spine ends, after checking that they touch and the drop zone is there.
    fn end(row: &Row) -> f32 {
        let (games, coming, room) = row.places();
        let all: Vec<Place> = games.into_iter().chain(coming).collect();
        for pair in all.windows(2) {
            assert_eq!(pair[0].x + pair[0].width, pair[1].x, "spines touch");
        }
        let end = all.last().map_or(0.0, |p| p.x + p.width);
        assert!(room.x <= end && room.x + room.width == 1104.0 && room.width >= 176.0, "{room:?}");
        end
    }

    #[test]
    fn the_drop_zone_is_always_in_sight_and_the_shelf_has_no_gap() {
        for n in [0, 1, 3, 9, 15, 19, 150] {
            let mut row = row(n);
            if (1..=20).contains(&n) {
                assert_eq!(end(&row), row.places().2.x, "{n} games are all in sight");
            }
            row.point(1.0);
            run(&mut row);
            end(&row);
            row.dropping(true);
            run(&mut row);
            end(&row);
            assert!(row.places().2.width >= 375.0);
        }
    }

    #[test]
    fn the_drop_zone_stands_right_over_the_key_or_is_plainly_wider() {
        for n in 1..=150 {
            let mut row = row(n);
            let width = row.places().2.width;
            assert!(width == 216.0 || width > 1.5 * 216.0, "{n} games: {width}");
            row.point(1.0);
            run(&mut row);
            let width = row.places().2.width;
            assert!(width == 216.0 || width > 1.5 * 216.0, "{n} games, one open: {width}");
        }
    }

    #[test]
    fn a_big_library_scrolls_and_the_open_game_is_whole() {
        let mut row = row(100);
        assert_eq!(row.places().0[0].width, NARROWEST);
        row.turn(-99999.0);
        run(&mut row);
        let space = row.places().2.x;
        assert_eq!(end(&row), space, "the last game can be seen");
        for x in [0.0, space - 1.0] {
            row.leave();
            row.point(x);
            run(&mut row);
            let open = row.places().0[row.open().unwrap()];
            assert!(open.x >= 0.0 && open.x + open.width <= space, "{open:?}");
        }
    }

    #[test]
    fn a_game_being_copied_is_in_sight() {
        let mut row = row(100);
        row.coming(1);
        run(&mut row);
        let (_, coming, room) = row.places();
        assert_eq!(coming[1].x + coming[1].width, room.x);
    }

    #[test]
    fn all_that_are_on_their_way_stand_there_and_the_first_is_in_sight() {
        for many in [3, 40] {
            let mut row = row(100);
            for left in (1..=many).rev() {
                row.coming(left);
                run(&mut row);
                end(&row);
                let (_, coming, room) = row.places();
                assert_eq!((coming.len(), coming[0].width), (left + 1, 0.0));
                assert!(coming[1].x >= 0.0 && coming[1].x + coming[1].width <= room.x, "{left}: {:?}", coming[1]);
            }
        }
        let mut row = row(3);
        row.coming(4);
        run(&mut row);
        let before = end(&row);
        row.coming(3);
        assert!((end(&row) - before).abs() <= 1.0, "nothing jumps when one is done");
    }

    #[test]
    fn the_mouse_can_rest_on_an_open_game() {
        let mut row = row(15);
        for x in (0..1104).step_by(7) {
            row.point(x as f32);
            let open = row.open();
            row.point(x as f32);
            assert_eq!(row.open(), open, "at {x}");
        }
    }

    #[test]
    fn a_new_game_grows_in_and_the_open_one_stays_open() {
        let mut row = row(4);
        row.point(130.0);
        assert_eq!(row.open(), Some(1));
        let mut all = keys(4);
        all.insert(0, GameKey::Catalog(9));
        row.set(&all.iter().collect::<Vec<_>>(), 0, true);
        assert_eq!(row.open(), Some(2));
        let first = row.places().0[0];
        assert_eq!((first.width, first.flash), (0.0, 1.0));
        run(&mut row);
        assert!(row.places().0[0].width > 60.0);
    }

    #[test]
    fn a_copied_game_flies_from_where_it_was_copied_to_its_place() {
        let mut row = row(4);
        row.coming(2);
        run(&mut row);
        let copied = row.places().1[1];
        let mut all = keys(4);
        all.insert(0, GameKey::Catalog(9));
        row.set(&all.iter().collect::<Vec<_>>(), 0, true);
        row.coming(1);
        let flight = |row: &Row| row.places().0[0].flight;
        let start = flight(&row).unwrap();
        assert_eq!((start.x, start.lift), (copied.x, 0.0), "it leaves from right there");
        let (mut last, mut high) = (start.x, 0.0_f32);
        while let Some(now) = flight(&row) {
            assert!(now.x <= last, "never back again");
            (last, high) = (now.x, high.max(now.lift));
            row.tick(1.0 / 60.0);
        }
        assert!((last - row.places().0[0].x).abs() <= 4.0, "it lands where it stands from then on: {last}");
        assert!(high > 0.9);
        run(&mut row);
        assert!(row.landed() && !row.landed(), "heard once");
    }

    #[test]
    fn a_copied_game_waits_where_it_is_and_then_flies() {
        let set = |row: &mut Row, order: &[i64], held: usize| {
            let keys: Vec<GameKey> = order.iter().map(|&n| GameKey::Catalog(n)).collect();
            row.set(&keys.iter().collect::<Vec<_>>(), held, true);
        };
        let near = |one: f32, other: f32| assert!((one - other).abs() <= 1.0, "{one} is not {other}");
        let mut row = row(4);
        row.coming(3);
        run(&mut row);
        // Two are copied, one after the other. Nothing moves.
        for (order, held, left) in [(&[0, 1, 2, 3, 9][..], 1, 2), (&[0, 1, 2, 3, 9, 8], 2, 1)] {
            let was = row.places().1[1];
            set(&mut row, order, held);
            row.coming(left);
            let now = *row.places().0.last().unwrap();
            assert_eq!((now.x, now.width, now.flight), (was.x, was.width, None));
            run(&mut row);
            assert!(!row.landed() && !row.flies());
        }
        // The first of them goes to the front. The other stays where it is, and then moves up.
        let was = row.places().0;
        set(&mut row, &[9, 0, 1, 2, 3, 8], 1);
        row.coming(1);
        let now = row.places().0;
        near(now[0].flight.unwrap().x, was[4].x);
        near(now[5].x, was[5].x);
        near(row.places().1[1].x, was[5].x + was[5].width);
        let mut last = now[5].x;
        while row.flies() {
            row.tick(1.0 / 60.0);
            near(row.places().0[5].x, last);
            last = row.places().0[5].x;
        }
        assert!(row.landed());
        run(&mut row);
        end(&row);
        // Opened, it is not taken away under the mouse: who asks is told.
        row.point(row.places().0[5].x + 5.0);
        assert!(row.is_open(&GameKey::Catalog(8)) && !row.is_open(&GameKey::Catalog(9)));
    }

    #[test]
    fn a_removed_game_falls_out_and_its_place_closes() {
        let near = |one: f32, other: f32| assert!((one - other).abs() <= 1.0, "{one} is not {other}");
        for (gone, left) in [(vec![1], vec![0, 2, 3]), (vec![3], vec![0, 1, 2]), (vec![0, 1, 2, 3], vec![])] {
            let gone: Vec<GameKey> = gone.into_iter().map(GameKey::Catalog).collect();
            let mut row = row(4);
            row.point(row.places().0[1].x + 1.0);
            run(&mut row);
            row.fall(|key| gone.contains(key));
            let before = row.places();
            assert!(!row.has_fallen(&gone[0]) && before.0.iter().all(|place| place.fall == 0.0));
            run(&mut row);
            assert!(gone.iter().all(|key| row.has_fallen(key)));
            let falls = row.places().0.iter().filter(|place| place.fall == 1.0).count();
            assert_eq!(
                (falls, row.open()),
                (gone.len(), if gone.contains(&GameKey::Catalog(1)) { None } else { Some(1) })
            );
            // It is gone now. Nothing jumps, and then the others are together again.
            let keys: Vec<GameKey> = left.into_iter().map(GameKey::Catalog).collect();
            let was = row.places();
            row.set(&keys.iter().collect::<Vec<_>>(), 0, true);
            let now = row.places();
            for (n, key) in keys.iter().enumerate() {
                let GameKey::Catalog(old) = key else { unreachable!() };
                near(now.0[n].x, was.0[*old as usize].x);
            }
            near(now.1[0].x + now.1[0].width, was.1[0].x + was.1[0].width);
            run(&mut row);
            end(&row);
        }
    }

    #[test]
    fn a_game_that_will_not_go_comes_back_up() {
        let mut row = row(3);
        row.fall(|key| *key == GameKey::Catalog(1));
        run(&mut row);
        row.point(row.places().0[1].x + 1.0);
        assert_eq!(row.open(), None, "there is nothing to open");
        row.fall(|_| false);
        run(&mut row);
        assert_eq!(row.places().0[1].fall, 0.0);
        row.point(row.places().0[1].x + 1.0);
        assert_eq!(row.open(), Some(1));
    }

    #[test]
    fn the_arrows_stop_at_the_ends() {
        let mut row = row(3);
        row.step(1);
        assert_eq!(row.open(), Some(0));
        row.step(-1);
        assert_eq!(row.open(), Some(0));
        (0..9).for_each(|_| row.step(1));
        assert_eq!(row.open(), Some(2));
        let mut none = Row::default();
        none.step(1);
        assert_eq!(none.open(), None);
    }

    /// Every place where a dash begins, counted from the zone's fixed right side, and where its words are.
    #[test]
    fn nothing_in_the_drop_zone_goes_back_and_forth() {
        for (from, to) in [(700.0, 100.0), (30.0, 700.0), (400.0, 30.0)] {
            let mut row = row(4);
            row.point(from);
            run(&mut row);
            row.point(to);
            let mut path: Vec<[f32; 5]> = Vec::new();
            loop {
                row.tick(1.0 / 60.0);
                let zone = row.places().2;
                path.push([zone.across, zone.down, zone.exact, zone.look.inset, zone.words_for]);
                if row.settle() {
                    break;
                }
            }
            for n in 0..5 {
                // Way back against the way it is going, as far as anybody could see it.
                let (mut top, mut bottom, mut turns, mut up) = (path[0][n], path[0][n], 0, None);
                for at in path.iter().map(|step| step[n]) {
                    (top, bottom) = (top.max(at), bottom.min(at));
                    if at < top - 0.5 && up != Some(false) {
                        turns += usize::from(up.is_some());
                        (up, bottom) = (Some(false), at);
                    }
                    if at > bottom + 0.5 && up != Some(true) {
                        turns += usize::from(up.is_some());
                        (up, top) = (Some(true), at);
                    }
                }
                assert!(turns <= 1, "{n} turns {turns} times: one soft landing is all");
            }
        }
    }
}
