//! Folders on this computer.

use std::{env, fs, io, path::PathBuf};

/// It ships inside the program, so it can never be missing or of another version.
const CATALOG: &[u8] = include_bytes!("../../../catalog/booty.db");

/// Puts the catalog where the database can open it, and gives its place. Reads and writes, so not for the drawing thread.
pub fn catalog() -> io::Result<PathBuf> {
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
