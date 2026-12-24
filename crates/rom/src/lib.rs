//! What a game file is and how to prepare it for sending. See ARCHITECTURE.md.
//!
//! Booty uses `identify`, `plan` and `prepare`. They stand on a port of DragonMinded's
//! public domain netboot tools (commit 7283a49) and arcadeutils 0.1.11, held
//! to its source by `parity/rom`.

pub mod binary_diff;
pub mod byte_util;
mod changes;
pub mod data;
pub mod eeprom;
pub mod error;
mod extras;
pub mod file_bytes;
pub mod generic_patch;
pub mod header;
mod identify;
mod prepare;
mod region;
pub mod rom_patch;
pub mod settings;
mod text;

pub use changes::MAX_CHANGED;
pub use error::{Error, Result};
pub use extras::{Extras, NoUnlock, OwnSetting, Plan, REGION, Takes, Wish, own_settings, plan, takes};
pub use identify::{AtomiswaveLabel, Identity, NaomiLabel, identify, sha1};
pub use prepare::{Choice, EepromPlan, Half, Image, Outcome, Patch, PrepareError, Request, prepare};
