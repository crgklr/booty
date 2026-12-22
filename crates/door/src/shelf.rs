//! The shelf: a row of spines with one game pulled out.
//!
//! `at` says which book is open, and may be between two: at 3.4 book 3 is mostly open and book 4 is opening.
//! Every book's place follows from it. The edges between books are springs chasing those places, so books are
//! shoved aside with weight, never overlap and never leave a gap.
//!
//! All touch on the shelf is judged here too, because only the shelf knows where its books are at that moment.
//! Books are counted without end in both directions and wrapped onto the games, so the shelf is a loop.

use crate::motion::{Clock, Feel, Finger, Spring};
use std::{collections::VecDeque, time::Duration};

pub const SCREEN: f32 = 1280.0;
/// Width of a closed book, and of the black spine at the left end.
pub const SPINE: f32 = 96.0;
/// Width of the open book: gameplay 800 x 600, exactly 4:3.
pub const OPEN: f32 = 800.0;
/// Gameplay ends and the controls start here.
pub const ROW: f32 = 600.0;
pub const PLAY: f32 = 200.0;
/// Books that can be on screen at once, with the shelf flying past closed.
pub const BOOKS: usize = 16;

/// Finger travel that turns a touch into a swipe.
const SLOP: f32 = 12.0;
/// With fewer games than this, the same game would be on screen twice, so the shelf has two ends instead.
const LOOPS_FROM: usize = 5;
/// Travel this far or more closes the books until the shelf is nearly there.
const FAR: f32 = 3.5;

/// How firmly `at` is pulled to its goal, in books. Damping is always 1, so it never passes a game twice.
const PICK: f32 = 13.0;
const SPIN: f32 = 2.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The black spine.
    Back,
    /// A closed book.
    Book(i64),
    Play,
    /// The open game's picture and title.
    More,
}

/// What a finished tap asks for. Pulling out another book is handled here and asks for nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Back,
    Play(usize),
    More(usize),
}

/// One book on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub book: i64,
    pub x: f32,
    pub width: f32,
    /// 0 closed, 1 fully open.
    pub open: f32,
}

#[derive(Debug)]
struct Touch {
    start: f32,
    x: f32,
    dragging: bool,
    /// The touch stopped a moving shelf, so it is not a tap.
    caught: bool,
    /// The book held by a swipe, and where across it.
    book: i64,
    share: f32,
    from: i64,
    target: Target,
}

#[derive(Debug)]
pub struct Shelf {
    games: usize,
    at: Spring,
    pull: f32,
    /// 1 when the pulled-out book may open, 0 when the shelf is flying past.
    spread: Spring,
    /// Left edges of the books from `first` on, one more than there are books.
    edges: VecDeque<Spring>,
    first: i64,
    /// 0 on screen, 1 gone to the right.
    away: f32,
    back: Spring,
    touch: Option<Touch>,
    finger: Finger,
    clock: Clock,
    moving: bool,
}

impl Shelf {
    /// A shelf with `open` pulled out, its books about to fly in from the right.
    pub fn new(games: usize, open: usize) -> Self {
        let mut shelf = Self {
            games,
            at: Spring::resting(open as f32),
            pull: PICK,
            spread: Spring::resting(1.0),
            edges: VecDeque::new(),
            first: 0,
            away: 0.0,
            back: Spring { target: 0.0, ..Spring::resting(-SPINE) },
            touch: None,
            finger: Finger::default(),
            clock: Clock::default(),
            moving: true,
        };
        shelf.first = shelf.first_wanted();
        for n in 0..=BOOKS as i64 {
            let target = shelf.place_of(shelf.first + n);
            shelf.edges.push_back(Spring { at: SCREEN + n as f32 * 60.0, velocity: 0.0, target });
        }
        shelf
    }

    /// The game shown by a book, or none past the end of a short shelf.
    pub fn game(&self, book: i64) -> Option<usize> {
        let games = self.games as i64;
        if self.loops() {
            usize::try_from(book.rem_euclid(games)).ok()
        } else {
            (0..games).contains(&book).then_some(book as usize)
        }
    }

    /// The book that is open, or will be.
    pub fn chosen(&self) -> i64 {
        self.at.target.round() as i64
    }

    pub fn chosen_game(&self) -> Option<usize> {
        self.game(self.chosen())
    }

    /// The chosen book is open enough for its clip to start.
    pub fn arrived(&self) -> bool {
        self.touch.as_ref().is_none_or(|t| !t.dragging)
            && self.away == 0.0
            && (self.at.target - self.at.at).abs() < 0.1
            && self.places().any(|p| p.book == self.chosen() && p.open > 0.95)
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    /// The part of the screen under the finger, to be lit.
    pub fn pressed(&self) -> Option<Target> {
        self.touch.as_ref().filter(|t| !t.dragging && !t.caught).map(|t| t.target)
    }

    pub fn places(&self) -> impl Iterator<Item = Place> {
        self.edges.iter().zip(self.edges.iter().skip(1)).enumerate().map(|(n, (left, right))| {
            let (book, width) = (self.first + n as i64, right.at - left.at);
            // Only the books being passed can open. The rest may stretch as they are pushed, but stay closed.
            let near = (1.5 - (book as f32 - self.at.at).abs()).min(self.spread.at).clamp(0.0, 1.0);
            let open = ((width - SPINE) / (OPEN - SPINE)).clamp(0.0, near);
            Place { book, x: left.at, width, open }
        })
    }

    /// Left edge of the black spine, which comes and goes on the other side.
    pub fn back_x(&self) -> f32 {
        self.back.at
    }

    /// Sends the books off to the right.
    pub fn leave(&mut self) {
        self.away = 1.0;
        self.back.target = -SPINE;
        self.touch = None;
        self.moving = true;
    }

    pub fn is_away(&self) -> bool {
        self.away > 0.0
    }

    pub fn gone(&self) -> bool {
        self.is_away() && self.edges.iter().all(|e| e.at > SCREEN)
    }

    /// Pulls out a book.
    pub fn choose(&mut self, book: i64) {
        self.go(book as f32, PICK);
    }

    /// Runs past many books and stops at `game`, like a slot machine.
    pub fn spin_to(&mut self, game: usize) {
        if !self.loops() {
            return self.choose(game as i64);
        }
        let games = self.games as i64;
        let from = self.at.at.round() as i64;
        let mut distance = (game as i64 - from).rem_euclid(games);
        while distance < 20 {
            distance += games;
        }
        self.go((from + distance) as f32, SPIN);
        self.at.velocity = SPIN * distance as f32;
    }

    pub fn down(&mut self, now: Duration, x: f32, y: f32) {
        self.finger.down(now, x);
        let target = self.under(x, y);
        let caught = self.at.velocity.abs() > 2.0;
        let from = self.chosen();
        if caught {
            self.at.velocity = 0.0;
            self.at.target = self.at.at;
        }
        self.touch = Some(Touch { start: x, x, dragging: false, caught, book: from, share: 0.5, from, target });
        self.moving = true;
    }

    pub fn moved(&mut self, now: Duration, x: f32) {
        self.finger.moved(now, x);
        let Some(mut touch) = self.touch.take() else { return };
        touch.x = x;
        if !touch.dragging && (x - touch.start).abs() > SLOP && touch.target != Target::Back {
            // Taking hold where the finger is now, not where it landed, starts the swipe without a jump.
            let at = self.at.at;
            touch.book = (self.first..self.first + BOOKS as i64)
                .rfind(|&book| self.place_at(book, at) <= x)
                .unwrap_or(self.first);
            let left = self.place_at(touch.book, at);
            touch.share = (x - left) / (self.place_at(touch.book + 1, at) - left);
            touch.dragging = true;
        }
        self.touch = Some(touch);
        self.moving = true;
    }

    /// Lifts the finger: a tap, or a throw at the finger's own speed.
    pub fn up(&mut self, now: Duration) -> Option<Ask> {
        let touch = self.touch.take()?;
        self.moving = true;
        if touch.dragging {
            self.throw(&touch, now);
            return None;
        }
        if touch.caught || (touch.x - touch.start).abs() > SLOP {
            self.choose(self.held(self.at.at.round()) as i64);
            return None;
        }
        match touch.target {
            Target::Back => Some(Ask::Back),
            Target::Play => self.chosen_game().map(Ask::Play),
            Target::More => self.chosen_game().map(Ask::More),
            Target::Book(book) => {
                if self.game(book).is_some() {
                    self.choose(book);
                }
                None
            }
        }
    }

    /// The touch was taken away, by the system or by a change of screen.
    pub fn cancel(&mut self) {
        if self.touch.take().is_some() {
            self.choose(self.held(self.at.at.round()) as i64);
        }
    }

    fn throw(&mut self, touch: &Touch, now: Duration) {
        let speed = self.finger.up(now);
        // How far the held point moves for each book turns the finger's speed into the shelf's.
        let (x, step) = (self.held_point(touch, self.at.at), 0.02);
        let per_book = (self.held_point(touch, self.at.at + step) - x) / step;
        let velocity = if per_book.abs() < 1.0 { 0.0 } else { (speed / per_book).clamp(-60.0, 60.0) };
        let mut goal = (self.at.at + velocity * 0.25).round();
        if speed.abs() > 250.0 && goal == touch.from as f32 {
            goal -= speed.signum();
        }
        let goal = self.held(goal);
        let distance = goal - self.at.at;
        let pull = if velocity * distance > 0.0 { (velocity / distance).clamp(7.0, 18.0) } else { PICK };
        self.go(goal, pull);
        self.at.velocity = velocity;
    }

    fn go(&mut self, goal: f32, pull: f32) {
        self.at.target = goal;
        self.pull = pull;
        self.spread.target = if (goal - self.at.at).abs() >= FAR { 0.0 } else { 1.0 };
        self.moving = true;
    }

    /// What is under a point right now.
    fn under(&self, x: f32, y: f32) -> Target {
        if x < SPINE {
            return Target::Back;
        }
        let Some(place) = self.places().find(|p| (p.x..p.x + p.width).contains(&x)) else { return Target::More };
        if place.book != self.chosen() || place.open < 0.6 {
            Target::Book(place.book)
        } else if y >= ROW && x >= place.x + place.width - PLAY {
            Target::Play
        } else {
            Target::More
        }
    }

    pub fn frame(&mut self, frame: Duration) {
        for dt in self.clock.steps(frame) {
            self.step(dt);
        }
        let dragging = self.touch.as_ref().is_some_and(|t| t.dragging);
        let mut still = !dragging && self.at.settle(0.002) && self.spread.settle(0.002) && self.back.settle(0.2);
        for edge in &mut self.edges {
            still &= edge.settle(0.2);
        }
        self.moving = !still;
    }

    fn step(&mut self, dt: f32) {
        let dragging = self.touch.as_ref().is_some_and(|t| t.dragging);
        if let Some(touch) = self.touch.take_if(|t| t.dragging) {
            let at = self.solve(&touch);
            self.at = Spring { at, velocity: 0.0, target: at };
            self.spread.target = 1.0;
            self.touch = Some(touch);
        } else {
            let left = (self.at.target - self.at.at).abs();
            if left < 1.2 {
                self.spread.target = 1.0;
                self.pull = self.pull.max(PICK);
            }
            self.at.step(dt, Feel { speed: self.pull, damping: 1.0 });
        }
        self.spread.step(dt, Feel { speed: 20.0, damping: 1.0 });
        self.back.step(dt, Feel { speed: 24.0, damping: 1.0 });
        self.follow();
        let at = self.at.at;
        for n in 0..self.edges.len() {
            let book = self.first + n as i64;
            let target = self.place_of(book);
            // Books farther from the open one are pushed a little later, so a shove travels along the shelf.
            let distance = (book as f32 - at).abs();
            let feel = if dragging {
                Feel { speed: 120.0, damping: 1.0 }
            } else {
                Feel { speed: 34.0 / (1.0 + 0.07 * distance), damping: 0.72 }
            };
            self.edges[n].target = target;
            self.edges[n].step(dt, feel);
        }
        for n in 1..self.edges.len() {
            let left = self.edges[n - 1].at;
            self.edges[n].at = self.edges[n].at.max(left + 8.0);
        }
    }

    /// Keeps the edges around the open book as it moves along the shelf.
    fn follow(&mut self) {
        let wanted = self.first_wanted();
        while self.first < wanted {
            self.edges.pop_front();
            let new = self.beyond(self.edges.back().copied(), self.first + BOOKS as i64 + 1, 1.0);
            self.edges.push_back(new);
            self.first += 1;
        }
        while self.first > wanted {
            self.edges.pop_back();
            self.first -= 1;
            let new = self.beyond(self.edges.front().copied(), self.first, -1.0);
            self.edges.push_front(new);
        }
    }

    /// An edge joining the shelf, moving along with its neighbor.
    fn beyond(&self, neighbor: Option<Spring>, book: i64, side: f32) -> Spring {
        let target = self.place_of(book);
        neighbor.map_or(Spring::resting(target), |n| Spring { at: n.at + side * SPINE, target, ..n })
    }

    /// Where a book's left edge belongs.
    fn place_of(&self, book: i64) -> f32 {
        self.place_at(book, self.at.at) + self.away * (SCREEN + SPINE)
    }

    fn place_at(&self, book: i64, at: f32) -> f32 {
        // The two books around `at` share one opening. This is the part of it to the left of this book.
        let ahead = book as f32 - at.floor();
        let opening = if ahead <= 0.0 {
            0.0
        } else if ahead <= 1.0 {
            1.0 - (at - at.floor())
        } else {
            1.0
        };
        2.0 * SPINE + (book as f32 - at) * SPINE + (OPEN - SPINE) * self.spread.at * opening
    }

    fn held_point(&self, touch: &Touch, at: f32) -> f32 {
        let left = self.place_at(touch.book, at);
        left + touch.share * (self.place_at(touch.book + 1, at) - left)
    }

    /// The `at` that puts the held point of the held book exactly under the finger.
    fn solve(&self, touch: &Touch) -> f32 {
        let (mut low, mut high) = (touch.book as f32 - 40.0, touch.book as f32 + 40.0);
        for _ in 0..24 {
            let middle = (low + high) / 2.0;
            if self.held_point(touch, middle) > touch.x { low = middle } else { high = middle }
        }
        let at = (low + high) / 2.0;
        let held = self.held(at);
        // Past the end of a short shelf it follows with a third of the movement.
        held + (at - held) / 3.0
    }

    fn held(&self, at: f32) -> f32 {
        if self.loops() { at } else { at.clamp(0.0, self.games.saturating_sub(1) as f32) }
    }

    fn loops(&self) -> bool {
        self.games >= LOOPS_FROM
    }

    fn first_wanted(&self) -> i64 {
        self.at.at.floor() as i64 - 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Shelf {
        /// Puts everything at rest where it belongs.
        fn rest(&mut self) {
            self.at = Spring::resting(self.at.target);
            self.spread = Spring::resting(1.0);
            self.back = Spring::resting(0.0);
            self.first = self.first_wanted();
            self.edges = (0..=BOOKS as i64).map(|n| Spring::resting(self.place_of(self.first + n))).collect();
            self.moving = false;
        }
    }

    const MS: fn(u64) -> Duration = Duration::from_millis;

    fn at_rest(games: usize, open: usize) -> Shelf {
        let mut shelf = Shelf::new(games, open);
        shelf.rest();
        shelf
    }

    fn run(shelf: &mut Shelf, ms: u64) {
        (0..ms / 10).for_each(|_| shelf.frame(MS(10)));
    }

    fn swipe(shelf: &mut Shelf, from: f32, to: f32, ms: u64) -> Option<Ask> {
        shelf.down(MS(0), from, 300.0);
        for n in 1..=ms / 10 {
            shelf.moved(MS(n * 10), from + (to - from) * (n * 10) as f32 / ms as f32);
            shelf.frame(MS(10));
        }
        shelf.up(MS(ms))
    }

    fn place(shelf: &Shelf, book: i64) -> Place {
        shelf.places().find(|p| p.book == book).unwrap()
    }

    #[test]
    fn at_rest_it_is_the_designs_grid() {
        let shelf = at_rest(15, 4);
        let grid = [(3, 96.0, 96.0), (4, 192.0, 800.0), (5, 992.0, 96.0), (6, 1088.0, 96.0), (7, 1184.0, 96.0)];
        for (book, x, width) in grid {
            let p = place(&shelf, book);
            assert_eq!((p.x, p.width), (x, width));
        }
        assert_eq!(place(&shelf, 4).open, 1.0);
        assert!(!shelf.moving());
    }

    #[test]
    fn books_come_in_and_settle_without_ever_crossing() {
        let mut shelf = Shelf::new(15, 0);
        for _ in 0..200 {
            shelf.frame(MS(10));
            assert!(shelf.places().all(|p| p.width >= 7.9), "a book was crushed");
        }
        assert!(!shelf.moving());
        assert_eq!(place(&shelf, 0).x, 192.0);
        assert_eq!(shelf.back_x(), 0.0);
    }

    #[test]
    fn a_tap_on_a_spine_pulls_it_out_and_asks_for_nothing() {
        let mut shelf = at_rest(15, 4);
        shelf.down(MS(0), 1130.0, 300.0);
        assert_eq!(shelf.pressed(), Some(Target::Book(6)));
        assert_eq!(shelf.up(MS(60)), None);
        run(&mut shelf, 1500);
        assert_eq!(shelf.chosen_game(), Some(6));
        assert_eq!(place(&shelf, 6).width, 800.0);
    }

    #[test]
    fn taps_find_play_more_and_back() {
        for (x, y, ask) in [
            (900.0, 700.0, Ask::Play(4)),
            (400.0, 700.0, Ask::More(4)),
            (500.0, 200.0, Ask::More(4)),
            (40.0, 700.0, Ask::Back),
        ] {
            let mut shelf = at_rest(15, 4);
            shelf.down(MS(0), x, y);
            assert_eq!(shelf.up(MS(50)), Some(ask));
        }
    }

    #[test]
    fn a_swipe_is_never_a_tap() {
        let mut shelf = at_rest(15, 4);
        assert_eq!(swipe(&mut shelf, 900.0, 860.0, 400), None);
        run(&mut shelf, 1000);
        assert_eq!(shelf.chosen(), 4, "a small slow drag falls back");
        shelf.down(MS(0), 900.0, 700.0);
        shelf.moved(MS(10), 860.0);
        assert_eq!(shelf.pressed(), None, "the light goes out as soon as it is a swipe");
        shelf.moved(MS(20), 900.0);
        assert_eq!(shelf.up(MS(30)), None, "coming back does not make it a tap again");
    }

    #[test]
    fn the_shelf_stays_under_the_finger() {
        let mut shelf = at_rest(15, 4);
        shelf.down(MS(0), 900.0, 300.0);
        shelf.moved(MS(10), 880.0);
        shelf.frame(MS(10));
        let share = (880.0 - 192.0) / 800.0;
        for x in [800.0, 650.0, 500.0, 700.0] {
            shelf.moved(MS(20), x);
            run(&mut shelf, 200);
            let p = place(&shelf, 4);
            assert!((p.x + share * p.width - x).abs() < 2.0, "{} is not under {x}", p.x + share * p.width);
        }
    }

    #[test]
    fn a_flick_moves_at_least_one_and_a_hard_one_on_the_spines_moves_several() {
        let mut shelf = at_rest(98, 10);
        swipe(&mut shelf, 700.0, 640.0, 50);
        assert_eq!(shelf.chosen(), 11);
        let mut shelf = at_rest(98, 10);
        swipe(&mut shelf, 300.0, 360.0, 50);
        assert_eq!(shelf.chosen(), 9);
        let mut shelf = at_rest(98, 10);
        swipe(&mut shelf, 1240.0, 1100.0, 60);
        assert!(shelf.chosen() >= 14, "{}", shelf.chosen());
    }

    #[test]
    fn a_touch_stops_a_flying_shelf_and_is_not_a_tap() {
        let mut shelf = at_rest(98, 0);
        shelf.spin_to(50);
        run(&mut shelf, 200);
        shelf.down(MS(0), 900.0, 700.0);
        assert_eq!(shelf.pressed(), None);
        assert_eq!(shelf.up(MS(40)), None);
        run(&mut shelf, 1500);
        assert_ne!(shelf.chosen_game(), Some(50));
        assert!(!shelf.moving());
    }

    #[test]
    fn random_lands_on_the_game_it_was_given() {
        for games in [5, 15, 98] {
            let mut shelf = Shelf::new(games, 0);
            shelf.spin_to(3);
            run(&mut shelf, 5000);
            assert_eq!(shelf.chosen_game(), Some(3));
            assert!(shelf.arrived() && !shelf.moving());
        }
    }

    #[test]
    fn a_long_shelf_is_a_loop_and_a_short_one_has_ends() {
        let shelf = at_rest(15, 0);
        assert_eq!(shelf.game(-1), Some(14));
        let mut short = at_rest(2, 0);
        assert_eq!(short.game(-1), None);
        swipe(&mut short, 300.0, 900.0, 100);
        run(&mut short, 1500);
        assert_eq!(short.chosen(), 0);
        let mut one = at_rest(1, 0);
        one.spin_to(0);
        swipe(&mut one, 900.0, 300.0, 100);
        run(&mut one, 1500);
        assert_eq!(one.chosen_game(), Some(0));
    }

    #[test]
    fn leaving_clears_the_screen() {
        let mut shelf = at_rest(15, 4);
        shelf.leave();
        run(&mut shelf, 1500);
        assert!(shelf.gone());
    }
}
