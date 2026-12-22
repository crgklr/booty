//! What the screens get. All of it is owned, so it can go to any thread.

use crate::{matching::MatchedBy, reader::Damage};
use booty_proto::{Options, System};
use std::{fmt, path::PathBuf};

/// Names a game for good, in the owner's data too. A file the catalog does not know goes by its filename.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GameKey {
    Catalog(i64),
    File(String),
}

impl fmt::Display for GameKey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Catalog(id) => write!(f, "g{id}"),
            Self::File(name) => write!(f, "f{name}"),
        }
    }
}

impl GameKey {
    /// Reads back what `to_string` wrote.
    pub fn parse(text: &str) -> Option<Self> {
        match text.split_at_checked(1)? {
            ("g", id) => id.parse().ok().map(Self::Catalog),
            ("f", name) => Some(Self::File(name.to_string())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
        let value = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        Some(Self::new(value[1], value[2], value[3]))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    /// The spine itself.
    pub field: Color,
    pub text: Color,
    /// PLAY and other blocks.
    pub accent: Color,
    pub accent_text: Color,
}

impl Colors {
    /// For a file the catalog does not know and that does not say its system.
    pub(crate) const PLAIN: Self = Self {
        field: Color::new(0x14, 0x10, 0x14),
        text: Color::new(0xFF, 0xFF, 0xFF),
        accent: Color::new(0xFF, 0xC8, 0x00),
        accent_text: Color::new(0x14, 0x10, 0x14),
    };
}

/// The part of a picture to show, as fractions of its width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// A picture file that was there at the last scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}

/// Part of a picture file.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub image: Image,
    pub crop: Crop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub seconds: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Horizontal,
    Vertical,
}

/// An installed game, as a spine or a row needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub key: GameKey,
    pub title: String,
    /// The title as two lines. The second may be empty.
    pub main_title: String,
    pub rest_of_title: String,
    /// `A` to `Z`, or `1` for everything else.
    pub letter: char,
    /// Unknown only for a file the catalog does not know and that does not say.
    pub system: Option<System>,
    pub genre: Option<String>,
    pub year: Option<u16>,
    pub developer: Option<String>,
    pub screen: Option<Screen>,
    pub colors: Colors,
    /// 96 wide by 200 high. A narrower spine takes the middle of it. `None`: show the system's.
    pub foot: Option<Picture>,
    pub square: Option<Picture>,
    /// 3 wide by 4 high.
    pub cover: Option<Picture>,
    pub clip: Option<Clip>,
    pub favorite: bool,
    /// Every file of this game is damaged, so it cannot be sent.
    pub damaged: bool,
}

/// Everything about one installed game.
#[derive(Debug, Clone, PartialEq)]
pub struct GamePage {
    pub game: Game,
    pub publisher: Option<String>,
    pub players: Option<u8>,
    pub modes: Option<String>,
    pub release_date: Option<String>,
    pub description: Option<String>,
    pub logo: Option<Image>,
    pub marquee: Option<Image>,
    pub flyer: Option<Image>,
    pub title_screen: Option<Image>,
    /// Screenshots, then artwork, best first.
    pub gallery: Vec<Image>,
    /// The file to send is the first. More than one when the folder holds the game twice.
    pub files: Vec<GameFile>,
    pub options: Options,
    /// An unlock is known for this game. Whether it fits this very file is for `crates/rom` to say.
    pub has_unlock: bool,
    /// Times it was sent and loaded.
    pub plays: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameFile {
    pub path: PathBuf,
    pub size: u64,
    pub matched_by: MatchedBy,
    pub damage: Option<Damage>,
}

/// A system with at least one installed game.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemShelf {
    pub system: System,
    pub name: String,
    pub description: Option<String>,
    pub colors: Colors,
    /// Craig's painting of it.
    pub art: Option<Image>,
    /// Parts of that painting, for a game with no picture: 88 wide by 200 high, and square.
    pub foot: Crop,
    pub square: Crop,
    pub games: usize,
    /// First and last year of the installed games.
    pub years: Option<(u16, u16)>,
}

/// Which installed games to list. The default is all of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub system: Option<System>,
    pub genre: Option<String>,
    /// As in [`Game::letter`].
    pub letter: Option<char>,
    pub favorites_only: bool,
}
