//! What the screens get. All of it is owned, so it can go to any thread.

use crate::{
    matching::MatchedBy,
    reader::{Damage, FileTakes},
};
use booty_proto::{Options, System};
use booty_rom::OwnSetting;
use std::{fmt, path::PathBuf, time::Duration};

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
    /// The whole file, with its fades.
    pub seconds: f32,
    /// On screen at this moment: a full picture, and a keyframe, so jumping here is cheap.
    pub start: Duration,
    /// The last full picture before the closing fade.
    pub end: Duration,
    /// The frame at `start`. Show it until the video runs and nothing changes on screen.
    pub poster: Option<Image>,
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
    /// The game being played, for where no clip runs. Hand-picked where the design chose one.
    pub still: Option<Image>,
    pub clip: Option<Clip>,
    pub favorite: bool,
    /// Every file of this game is damaged, so it cannot be sent.
    pub damaged: bool,
    /// A normal cabinet cannot be fitted for this game. [`Needs::note`] says what is missing.
    pub special: bool,
}

/// The options to offer for a game, and no others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Takes {
    pub unlock: bool,
    pub free_play: bool,
    pub mute_attract: bool,
    /// The game's own settings that can be changed as things are, in the order of its definition file.
    pub settings: Vec<OwnSetting>,
}

/// Everything about one installed game.
#[derive(Debug, Clone, PartialEq)]
pub struct GamePage {
    pub game: Game,
    /// What tells this version from the others of the same game: `Export`, `512 MB`.
    pub version: Option<String>,
    /// The main entry of the same game, which may not be installed.
    pub version_of: Option<GameKey>,
    pub needs: Needs,
    pub publisher: Option<String>,
    pub players: Option<u8>,
    /// How it is played: `3 on 3 tag`. Show it instead of `players`.
    pub play_style: Option<String>,
    /// Hand-written, for a few games.
    pub highlight: Option<Highlight>,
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
    /// What to offer. The service refuses to send this game with anything else.
    pub takes: Takes,
    /// Times it was sent and loaded.
    pub plays: u32,
}

/// What stands out about a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Highlight {
    /// Who is in it, in capitals, in the rows the design breaks them into.
    Roster(Vec<Vec<String>>),
    /// One sentence.
    Line(String),
}

/// Someone to thank on the About page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub name: String,
    pub url: Option<String>,
    /// In the order of [`Gave`].
    pub gave: Vec<Gave>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gave {
    /// Descriptions.
    Words,
    /// Years, makers, controls, and what files are recognized by.
    Facts,
    Pictures,
    Video,
    /// Code that Booty is built on.
    Tools,
}

impl Gave {
    /// The words of `credit_gives` in the catalog.
    pub(crate) fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "words" => Self::Words,
            "facts" => Self::Facts,
            "pictures" => Self::Pictures,
            "video" => Self::Video,
            "tools" => Self::Tools,
            _ => return None,
        })
    }
}

/// What a game asks of the cabinet. All empty for a file the catalog does not know.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// In words: `steering wheel and pedals`. `None`: not known.
    pub controls: Option<String>,
    /// What to fit beyond a joystick and buttons.
    pub fit: Vec<Need>,
    /// A sentence to show, when there is something to say: `Needs the turntables and fader.`
    pub note: Option<String>,
    /// NetDIMM memory, where known.
    pub memory_mb: Option<u16>,
    /// Systems that can start it.
    pub runs_on: Vec<System>,
    /// A cabinet set to this region will not start it.
    pub refused_by: Option<Region>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Need {
    VerticalMonitor,
    Wheel,
    Gun,
    MountedGun,
    Keyboard,
    AnalogStick,
    TwinSticks,
    Trackball,
    TouchScreen,
    MahjongPanel,
    FishingRod,
    FlightControls,
    Handlebar,
    Maracas,
    Skateboard,
    Cockpit,
    Bat,
    Turntable,
    Tambourine,
    /// A seat of its own for each player, joined to a main cabinet.
    Terminal,
    CardReader,
    CardScanner,
    MotionCabinet,
}

impl Need {
    /// The words of `game_needs` in the catalog.
    pub(crate) fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "vertical monitor" => Self::VerticalMonitor,
            "wheel" => Self::Wheel,
            "gun" => Self::Gun,
            "mounted gun" => Self::MountedGun,
            "keyboard" => Self::Keyboard,
            "analog stick" => Self::AnalogStick,
            "twin sticks" => Self::TwinSticks,
            "trackball" => Self::Trackball,
            "touch screen" => Self::TouchScreen,
            "mahjong panel" => Self::MahjongPanel,
            "fishing rod" => Self::FishingRod,
            "flight controls" => Self::FlightControls,
            "handlebar" => Self::Handlebar,
            "maracas" => Self::Maracas,
            "skateboard" => Self::Skateboard,
            "cockpit" => Self::Cockpit,
            "bat" => Self::Bat,
            "turntable" => Self::Turntable,
            "tambourine" => Self::Tambourine,
            "terminal" => Self::Terminal,
            "card reader" => Self::CardReader,
            "card scanner" => Self::CardScanner,
            "motion cabinet" => Self::MotionCabinet,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Japan,
    Usa,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameFile {
    pub path: PathBuf,
    pub size: u64,
    pub matched_by: MatchedBy,
    pub damage: Option<Damage>,
    pub takes: FileTakes,
    /// The four-character code in the file.
    pub serial: Option<String>,
}

/// A system with at least one installed game.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemShelf {
    pub system: System,
    /// Names Craig's painting of it among the door's own pictures: `naomi2`.
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub colors: Colors,
    /// Parts of the painting, for a game with no picture: 88 wide by 200 high, and square.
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
