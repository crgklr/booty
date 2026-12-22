//! Which screen is showing, where Back goes, and the move from one screen to the next.

use crate::{
    Kind,
    motion::{Clock, Feel, Spring},
};
use booty_library::{Filter, GameKey, System};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    Splash,
    /// First-time setup: finding the cabinet, then the games found.
    Setup,
    Home,
    System(System),
    /// Titles in rows, by letter: one system's, or everything.
    List(Option<System>),
    /// Covers, for a library that fits on one screen.
    Wall,
    Favorites,
    Shelf(Filter),
    Page(GameKey),
    /// Asks before a game that may be in use is replaced.
    Replace(GameKey),
    /// Whatever the cabinet is doing: loading, playing, or what went wrong.
    Cabinet,
    /// Asks before a send that has begun is stopped.
    Cancel,
    Settings,
    /// Choosing the game that loads when the cabinet turns on.
    Pick,
    Address,
    Name,
    ShutDown,
    Idle,
}

impl Screen {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Splash => Kind::Splash,
            Self::Setup => Kind::Setup,
            Self::Home => Kind::Home,
            Self::System(_) => Kind::System,
            Self::List(_) => Kind::List,
            Self::Wall => Kind::Wall,
            Self::Favorites => Kind::Favorites,
            Self::Shelf(_) => Kind::Shelf,
            Self::Page(_) => Kind::Page,
            Self::Replace(_) => Kind::Replace,
            Self::Cabinet => Kind::Cabinet,
            Self::Cancel => Kind::Cancel,
            Self::Settings => Kind::Settings,
            Self::Pick => Kind::Pick,
            Self::Address => Kind::Address,
            Self::Name => Kind::Name,
            Self::ShutDown => Kind::ShutDown,
            Self::Idle => Kind::Idle,
        }
    }
}

/// Home is always at the bottom, so Back always leads somewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Nav {
    splash: bool,
    above_home: Vec<Screen>,
}

impl Nav {
    pub fn new() -> Self {
        Self { splash: true, above_home: Vec::new() }
    }

    pub fn now(&self) -> &Screen {
        if self.splash { &Screen::Splash } else { self.above_home.last().unwrap_or(&Screen::Home) }
    }

    /// An open screen of this kind, whether or not something lies over it.
    pub fn find(&self, kind: Kind) -> Option<&Screen> {
        self.above_home.iter().find(|s| s.kind() == kind)
    }

    /// Goes to a screen. Going to one that is already open goes back to it, so Back never repeats itself.
    pub fn open(&mut self, screen: Screen) {
        self.splash = screen == Screen::Splash;
        match screen {
            Screen::Splash => {}
            Screen::Home => self.above_home.clear(),
            _ => {
                // One of each kind: two shelves or two game pages on top of each other lead nowhere useful.
                let kept = self.above_home.iter().position(|s| s.kind() == screen.kind());
                self.above_home.truncate(kept.unwrap_or(self.above_home.len()));
                self.above_home.push(screen);
            }
        }
    }

    pub fn back(&mut self) {
        self.above_home.pop();
    }

    /// Forgets the screens that led to a send, so Back from the cabinet's screen does not ask to send again.
    pub fn forget(&mut self, kind: Kind) {
        self.above_home.retain(|s| s.kind() != kind);
    }

    /// Forgets pages of games that are gone from the shelf.
    pub fn keep_games(&mut self, there: impl Fn(&GameKey) -> bool) {
        self.above_home.retain(|s| match s {
            Screen::Page(key) | Screen::Replace(key) => there(key),
            _ => true,
        });
    }
}

/// The move between two screens. The higher of them slides in over the other, or slides away from it, so going back
/// is the same movement the other way. A new move takes over at once from one still under way.
#[derive(Debug)]
pub struct Stage {
    now: Kind,
    other: Option<Kind>,
    /// How far the higher screen is from its place: 0 there, 1 gone.
    away: Spring,
    clock: Clock,
}

impl Stage {
    pub fn new() -> Self {
        Self { now: Kind::Splash, other: None, away: Spring::resting(0.0), clock: Clock::default() }
    }

    pub fn go(&mut self, to: Kind) {
        if to == self.now {
            return;
        }
        let from = std::mem::replace(&mut self.now, to);
        let entering = height(to) > height(from);
        if self.other.replace(from) != Some(to) {
            self.away = Spring::resting(if entering { 1.0 } else { 0.0 });
        }
        self.away.target = if entering { 0.0 } else { 1.0 };
    }

    /// Shows a screen with no movement.
    #[cfg(any(test, feature = "dev"))]
    pub fn cut(&mut self, to: Kind) {
        (self.now, self.other, self.away) = (to, None, Spring::resting(0.0));
    }

    pub fn now(&self) -> Kind {
        self.now
    }

    pub fn other(&self) -> Option<Kind> {
        self.other
    }

    /// The screen that moves.
    pub fn upper(&self) -> Kind {
        self.other.filter(|&other| height(other) > height(self.now)).unwrap_or(self.now)
    }

    pub fn away(&self) -> f32 {
        self.away.at.clamp(0.0, 1.0)
    }

    pub fn moving(&self) -> bool {
        self.other.is_some()
    }

    /// The move is over, for a screen that moves its own parts.
    pub fn arrived(&mut self) {
        self.other = None;
        self.away = Spring::resting(0.0);
    }

    pub fn frame(&mut self, time: Duration) {
        for dt in self.clock.steps(time) {
            self.away.step(dt, Feel { speed: 19.0, damping: 1.0 });
        }
        if self.away.settle(0.003) {
            self.arrived();
        }
    }
}

/// Which screens lie over which. The same order as in ui/app.slint.
pub fn height(kind: Kind) -> usize {
    use Kind::*;
    const ORDER: [Kind; 20] = [
        None, Splash, Home, Setup, NoGames, System, List, Wall, Favorites, Shelf, Page, Replace, Cabinet, Cancel,
        Settings, Pick, Address, Name, ShutDown, Idle,
    ];
    ORDER.iter().position(|k| *k == kind).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(system: Option<System>) -> Screen {
        Screen::Shelf(Filter { system, ..Filter::default() })
    }

    #[test]
    fn back_always_ends_at_home() {
        let mut nav = Nav::new();
        assert_eq!(*nav.now(), Screen::Splash);
        nav.open(Screen::Home);
        nav.back();
        assert_eq!(*nav.now(), Screen::Home);
        nav.open(shelf(None));
        nav.open(Screen::Page(GameKey::Catalog(1)));
        nav.open(shelf(Some(System::Naomi)));
        assert_eq!(*nav.now(), shelf(Some(System::Naomi)));
        nav.back();
        assert_eq!(*nav.now(), Screen::Home, "the same kind of screen is never stacked twice");
    }

    #[test]
    fn a_question_that_was_answered_is_not_asked_by_back() {
        let mut nav = Nav::new();
        nav.open(shelf(None));
        nav.open(Screen::Replace(GameKey::Catalog(1)));
        nav.forget(Kind::Replace);
        nav.open(Screen::Cabinet);
        nav.back();
        assert_eq!(*nav.now(), shelf(None));
    }

    #[test]
    fn pages_of_games_that_are_gone_go_too() {
        let mut nav = Nav::new();
        nav.open(shelf(None));
        nav.open(Screen::Page(GameKey::Catalog(1)));
        nav.keep_games(|_| false);
        assert_eq!(*nav.now(), shelf(None));
    }

    #[test]
    fn going_back_mid_move_turns_around_where_it_is() {
        let frame = Duration::from_millis(16);
        let mut stage = Stage::new();
        stage.cut(Kind::Shelf);
        stage.go(Kind::Page);
        assert_eq!((stage.away(), stage.upper()), (1.0, Kind::Page));
        (0..5).for_each(|_| stage.frame(frame));
        let half = stage.away();
        assert!(half > 0.05 && half < 0.95);
        stage.go(Kind::Shelf);
        assert_eq!((stage.away(), stage.upper()), (half, Kind::Page), "no jump");
        (0..60).for_each(|_| stage.frame(frame));
        assert!(!stage.moving());
        assert_eq!(stage.now(), Kind::Shelf);
    }

    #[test]
    fn a_third_screen_can_take_over() {
        let mut stage = Stage::new();
        stage.cut(Kind::Home);
        stage.go(Kind::Shelf);
        stage.go(Kind::Cabinet);
        assert_eq!((stage.now(), stage.other(), stage.away()), (Kind::Cabinet, Some(Kind::Shelf), 1.0));
    }
}
