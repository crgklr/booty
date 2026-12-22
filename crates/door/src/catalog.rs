//! What the door needs to know about the owner's games, and nothing about where it comes from.

use booty_proto::System;
use std::path::PathBuf;

/// Where the games come from. The `library` crate stands behind this.
pub trait Library: Send {
    /// Everything on the shelf now. Called away from the drawing thread; it may read the disk.
    fn load(&mut self) -> anyhow::Result<Catalog>;
}

/// The installed games, in shelf order, and the systems that have at least one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    pub systems: Vec<SystemEntry>,
    pub games: Vec<Game>,
    /// Pictures for the logo on the splash screen, in an order whose brightness never jumps.
    pub splash: Vec<Picture>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SystemEntry {
    pub system: System,
    /// First and last year of its games.
    pub years: Option<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub id: Option<i64>,
    pub system: System,
    /// The title in two parts, such as "Dead or Alive 2" and "Millennium". The second is often empty.
    pub main: String,
    pub rest: String,
    pub maker: String,
    pub year: Option<u16>,
    pub favorite: bool,
    pub colors: Colors,
    /// The face at the foot of its spine, and the same face for a square.
    pub foot: Option<Picture>,
    pub square: Option<Picture>,
    /// A picture of the game being played, shown until its clip starts and when it has none.
    pub still: Option<Picture>,
    pub clip: Option<PathBuf>,
}

/// A game's own colors, as 0xRRGGBB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub field: u32,
    pub text: u32,
    pub accent: u32,
    pub accent_text: u32,
}

/// Part of a picture file.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub path: PathBuf,
    pub part: Part,
}

/// The part of a picture worth showing, in shares of the picture's own size. A space of another shape gets the
/// middle of it, never a stretched one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Part {
    pub const WHOLE: Self = Self { left: 0.0, top: 0.0, width: 1.0, height: 1.0 };
}

/// Which games a shelf holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    All,
    System(System),
}

impl Catalog {
    /// Lets go of art that is not on the card, so a screen lays itself out for what it really has. Reads the disk.
    pub fn forget_missing_art(&mut self) {
        let here = |p: &Picture| p.path.is_file();
        self.splash.retain(here);
        for game in &mut self.games {
            for picture in [&mut game.foot, &mut game.square, &mut game.still] {
                picture.take_if(|p| !here(p));
            }
            game.clip.take_if(|clip| !clip.is_file());
        }
    }

    /// Positions in `games` of the ones in a set, in shelf order.
    pub fn members(&self, set: Set) -> Vec<usize> {
        let wanted = |g: &Game| match set {
            Set::All => true,
            Set::System(system) => g.system == system,
        };
        (0..self.games.len()).filter(|&i| wanted(&self.games[i])).collect()
    }

    pub fn count(&self, set: Set) -> usize {
        self.members(set).len()
    }

    pub fn favorites(&self) -> usize {
        self.games.iter().filter(|g| g.favorite).count()
    }

    pub fn find(&self, id: Option<i64>) -> Option<usize> {
        id.and_then(|id| self.games.iter().position(|g| g.id == Some(id)))
    }
}

/// The name on a system's block. These are product names, so they are never translated.
pub fn system_name(system: System) -> &'static str {
    match system {
        System::Naomi => "NAOMI",
        System::Naomi2 => "NAOMI 2",
        System::Triforce => "TRIFORCE",
        System::Chihiro => "CHIHIRO",
        System::Atomiswave => "ATOMISWAVE",
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn game(id: i64, system: System) -> Game {
        Game {
            id: Some(id),
            system,
            main: format!("Game {id}"),
            rest: String::new(),
            maker: "Sega".into(),
            year: Some(2000),
            favorite: id == 2,
            colors: Colors { field: 0, text: 0, accent: 0, accent_text: 0 },
            foot: None,
            square: None,
            still: None,
            clip: None,
        }
    }

    #[test]
    fn sets_keep_shelf_order_and_count_only_their_own() {
        let games = vec![game(1, System::Naomi), game(2, System::Atomiswave), game(3, System::Naomi)];
        let catalog = Catalog { games, ..Default::default() };
        assert_eq!(catalog.members(Set::System(System::Naomi)), [0, 2]);
        assert_eq!(catalog.count(Set::All), 3);
        assert_eq!(catalog.count(Set::System(System::Naomi2)), 0);
        assert_eq!(catalog.favorites(), 1);
        assert_eq!(catalog.find(Some(3)), Some(2));
        assert_eq!(catalog.find(None), None);
    }
}
