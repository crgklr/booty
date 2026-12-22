//! Which screen is showing, and where Back goes.

use crate::catalog::Set;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Splash,
    Home,
    Shelf(Set),
}

/// Home is always at the bottom, so Back always leads somewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nav {
    splash: bool,
    above_home: Vec<Screen>,
}

impl Nav {
    pub fn new() -> Self {
        Self { splash: true, above_home: Vec::new() }
    }

    pub fn now(&self) -> Screen {
        if self.splash { Screen::Splash } else { self.above_home.last().copied().unwrap_or(Screen::Home) }
    }

    /// Goes to a screen. Going to one that is already open goes back to it, so Back never repeats itself.
    pub fn open(&mut self, screen: Screen) {
        self.splash = screen == Screen::Splash;
        match screen {
            Screen::Splash => {}
            Screen::Home => self.above_home.clear(),
            Screen::Shelf(_) => {
                let kept = self.above_home.iter().position(|s| *s == screen).unwrap_or(self.above_home.len());
                self.above_home.truncate(kept);
                self.above_home.push(screen);
            }
        }
    }

    pub fn back(&mut self) -> Screen {
        self.above_home.pop();
        self.now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_proto::System;

    #[test]
    fn back_always_ends_at_home() {
        let mut nav = Nav::new();
        assert_eq!(nav.now(), Screen::Splash);
        nav.open(Screen::Home);
        assert_eq!(nav.back(), Screen::Home);
        nav.open(Screen::Shelf(Set::All));
        nav.open(Screen::Shelf(Set::System(System::Naomi)));
        nav.open(Screen::Shelf(Set::All));
        assert_eq!(nav.now(), Screen::Shelf(Set::All));
        assert_eq!(nav.back(), Screen::Home, "the same screen is never stacked twice");
    }
}
