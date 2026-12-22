//! Booty's door: the screens, touch, animation and video. See ARCHITECTURE.md.

mod app;
mod cabinet;
mod catalog;
#[cfg(feature = "dev")]
mod dev;
mod home;
mod ink;
mod meter;
mod motion;
mod nav;
mod pictures;
mod shelf;
mod splash;
mod video;

#[allow(unsafe_code)] // Slint's generated code uses it for its item tables.
mod screens {
    slint::include_modules!();
}
pub(crate) use screens::*;

pub use app::run;
