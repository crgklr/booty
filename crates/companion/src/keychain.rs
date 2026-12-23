//! A person's ScreenScraper login in the system's keychain. Where there is none, it lasts as long as the app is open.
//!
//! Every call can wait for the person to unlock the keychain, so none belongs on the drawing thread.

use booty_outfit::Login;
use keyring::{Entry, Error};

const SERVICE: &str = "Booty ScreenScraper";
/// Name and password together, so there is one thing to find, to replace and to forget.
const USER: &str = "login";

pub fn load() -> Option<Login> {
    let text = Entry::new(SERVICE, USER).and_then(|entry| entry.get_password()).inspect_err(note).ok()?;
    let (name, password) = text.split_once('\n')?;
    Some(Login::new(name, password))
}

pub fn save(name: &str, password: &str) {
    let text = format!("{}\n{password}", name.trim());
    let _ = Entry::new(SERVICE, USER).and_then(|entry| entry.set_password(&text)).inspect_err(note);
}

pub fn forget() {
    let _ = Entry::new(SERVICE, USER).and_then(|entry| entry.delete_credential()).inspect_err(note);
}

/// Only the kind of trouble: some of these errors carry what was stored.
fn note(error: &Error) {
    match error {
        Error::NoEntry => {}
        Error::NoDefaultStore | Error::NoStorageAccess(_) => log::info!("no keychain here"),
        _ => log::warn!("the keychain did not work"),
    }
}
