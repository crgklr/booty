//! On Windows, the only part of Booty that runs with administrator rights. The app starts it; see `windows/writer.rs`.
//! Elsewhere the system hands over the drive and this is not used.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    std::process::exit(booty_cardmaker::helper(std::env::args().nth(1)));
}
