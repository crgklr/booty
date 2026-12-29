//! Folders on this computer.

use booty_library::list_number;
use std::{env, fs, io, path::PathBuf};

/// It ships inside the program, so it can never be missing or of another version.
const CATALOG: &[u8] = include_bytes!("../../../catalog/booty.db");

/// A newer one than that, if there has been one. See [`crate::newer_games`].
pub const NEWER: &str = "newer booty.db";

/// The newest catalog on this computer. Reads and writes, so not for the drawing thread.
pub fn catalog() -> io::Result<PathBuf> {
    let (own, newer) = (own_catalog()?, kept().join(NEWER));
    // A new version of the app can bring a newer one than the last that was downloaded.
    let better = list_number(&newer).is_some_and(|number| Some(number) > list_number(&own));
    Ok(if better { newer } else { own })
}

/// Puts the app's own where the database can open it.
fn own_catalog() -> io::Result<PathBuf> {
    let file = kept().join("booty.db");
    if fs::read(&file).is_ok_and(|there| there == CATALOG) {
        return Ok(file);
    }
    fs::create_dir_all(kept())?;
    // Another window of the app may be reading the old one, so it is replaced whole.
    let new = kept().join(format!("booty.db.{}", std::process::id()));
    fs::write(&new, CATALOG)?;
    fs::rename(&new, &file)?;
    Ok(file)
}

/// For downloads and notes. Losing it costs nothing but time.
pub fn kept() -> PathBuf {
    let home = env::var_os("HOME").map(PathBuf::from);
    let folder = if cfg!(target_os = "macos") {
        home.map(|home| home.join("Library/Caches"))
    } else if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        // The rule is that a path that is not absolute does not count.
        let named = env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        named.or_else(|| home.map(|home| home.join(".cache")))
    };
    folder.unwrap_or_else(env::temp_dir).join("booty")
}
