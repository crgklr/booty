//! Booty's companion app: the window. What SD cards, games and art need is in `booty-cardmaker` and `booty-outfit`;
//! what to do next is in `flow`; the look is shared with the door in `booty-ui`. See COMPANION.md.

mod clip;
mod desk;
#[cfg(feature = "dev")]
mod dev;
mod flow;
mod keychain;
mod newer_games;
mod opening;
mod pace;
mod places;
mod release;
mod renew;
mod report;
mod row;
mod sound;
mod window;
mod zone;

#[allow(unsafe_code)] // Slint's generated code uses it for its item tables.
mod screens {
    slint::include_modules!();
}
pub(crate) use screens::*;
booty_ui::connect_lettering!(Ink<'_>, Face, Fit);

pub use report::start_log;

use booty_cardmaker::CardMaker;
use booty_outfit::{Card, OpenProblem, Outfit, ScreenScraper, Setup};
use std::sync::Arc;

#[cfg(all(feature = "dev", not(debug_assertions)))]
compile_error!("the `dev` feature pretends SD cards and must never be in a release build");

pub fn run() -> anyhow::Result<()> {
    #[cfg(feature = "dev")]
    if let Some(world) = dev::world()? {
        return window::run(world);
    }
    window::run(world())
}

fn world() -> desk::World {
    desk::World {
        maker: CardMaker::new(places::kept().join("downloads")),
        site: Arc::new(ScreenScraper::new()),
        open: Arc::new(|folder| {
            let catalog = places::catalog().map_err(|e| OpenProblem::Catalog(e.to_string()))?;
            let setup = Setup { catalog, cache: places::kept().join("SD cards") };
            Ok(Arc::new(Card::open(folder, &setup)?) as Arc<dyn Outfit>)
        }),
        newer_games: newer_games::address().map(|address| Arc::new(move || newer_games::look(address)) as _),
        newest: release::address().map(|address| Arc::new(move || release::look(address)) as _),
        renew: renew::Installed::find(places::kept().join("downloads")).map(|app| Arc::new(app) as _),
        keychain: true,
    }
}
