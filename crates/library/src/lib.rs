//! The catalog, the owner's data and the Games folder. How to use it is in this crate's README.md.
//!
//! The catalog is read into memory once and never written. Everything returned is plain owned data.
//! Calls that read or write the owner's data touch the disk, so none belong on the drawing thread.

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

pub use booty_proto::{Options, System};
pub use catalog::CatalogError;
pub use folder::{ScanError, ScanReport, ScanStep};
pub use letters::{LetterGroup, letter_groups};
pub use library::{Library, Places};
pub use matching::MatchedBy;
pub use model::{
    Clip, Color, Colors, Credit, Crop, Filter, Game, GameFile, GameKey, GamePage, Gave, Highlight, Image, Need, Needs,
    Picture, Region, Screen, SystemShelf,
};
pub use owner::{Cabinet, OwnerError, OwnerHealth, Play, PlayId, PlayResult};
pub use reader::{Damage, Inside, ReadInside, ReadProblem, Takes};
pub use rom_reader::RomReader;
