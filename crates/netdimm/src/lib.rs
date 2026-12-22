//! The NetDIMM network protocol: sending games to a Sega cabinet over Ethernet.
//!
//! A Rust version of the `netdimm` package from DragonMinded's public domain netboot tools (commit 7283a49).
//! `parity/netdimm` runs the original and this crate side by side; its `deviations.md` lists every known difference.
//! That proves this crate behaves like the original. Only a real cabinet proves that either of them works.

mod error;
mod message;
mod netdimm;
mod network;
pub mod pretend;
mod types;

pub use error::Error;
pub use message::*;
pub use netdimm::{NetDimm, SendOptions, Settings, crc};
pub use network::{Network, PORT, Stream, Tcp, TcpLink};
pub use types::*;

pub type Result<T> = std::result::Result<T, Error>;
