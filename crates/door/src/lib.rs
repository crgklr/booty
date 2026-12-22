//! Booty's door: the screens, touch, animation and video. See ARCHITECTURE.md.

mod alive;
mod app;
mod cabinet;
#[cfg(feature = "dev")]
mod dev;
mod flip;
mod home;
mod ink;
mod keys;
mod letters;
mod light;
mod meter;
mod motion;
mod nav;
mod pictures;
mod shelf;
mod slam;
mod splash;
mod stock;
mod trip;
mod trouble;
mod video;

#[allow(unsafe_code)] // Slint's generated code uses it for its item tables.
mod screens {
    slint::include_modules!();
}
pub(crate) use screens::*;

pub use app::run;
