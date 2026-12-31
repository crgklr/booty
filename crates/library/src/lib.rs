//! The catalog, the owner's data and the Games folder. How to use it is in this crate's README.md.
//!
//! The catalog is read into memory once and never written. Everything returned is plain owned data.
//! Calls that read or write the owner's data touch the disk, so none belong on the drawing thread.

mod art;
mod catalog;
mod folder;
mod letters;
mod library;
mod matching;
mod model;
mod names;
mod owner;
mod reader;
mod rom_reader;

pub use art::{Art, ArtClip, ArtFrom};
pub use booty_proto::{Options, System};
pub use booty_rom::OwnSetting;
pub use catalog::{CatalogError, list_number};
pub use folder::{Leaning, ScanError, ScanReport, ScanStep, title_of};
pub use letters::{LetterGroup, letter_groups};
pub use library::{FREE_PLAY, Library, Places, Recognized};
pub use matching::MatchedBy;
pub use model::{
    Clip, Color, Colors, Credit, Crop, Filter, Game, GameFile, GameKey, GamePage, Gave, Highlight, Image, Need, Needs,
    Picture, Region, Screen, SystemShelf, Takes,
};
pub use owner::{Cabinet, OwnerError, OwnerHealth, Play, PlayId, PlayResult};
pub use reader::{Damage, FileTakes, Inside, ReadInside, ReadProblem};
pub use rom_reader::RomReader;
