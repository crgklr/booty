//! Knows what is on a Booty SD card: which games, and what art they lack. Copies games in, removes them and downloads art.
//! It knows nothing about screens. How to use it is in this crate's README.md.
//!
//! Every call can take long and none belongs on the drawing thread. All of them report progress and can be cancelled.

mod api;
mod card;
mod drive;
mod dropped;
mod fetch;
mod login;
mod mp4;
pub mod play;
pub mod pretend;
mod screenscraper;
mod still;
#[cfg(test)]
mod tests;
mod web;

pub use api::{
    Account, AddReport, AddStep, Added, ArtFile, ArtProblem, ArtReport, ArtStep, ArtWanted, Cancel, CardGame,
    CardProblem, Dropped, GameArt, Limit, LoginProblem, OpenProblem, Outfit, Refused, RemoveReport, Removing, Shelf,
    Site, Space, Stopped, size,
};
pub use booty_library::{Game, GameKey, ScanStep, System};
pub use card::{Card, Setup};
pub use login::Login;
pub use screenscraper::ScreenScraper;
