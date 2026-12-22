//! Stand-ins for Booty's two programs, used until the real ones are built and by the card's own tests.
//! Each does what the real one needs from the card, tries what it must not be able to do, and logs both.

use std::{
    env, fmt,
    fs::{self, File},
    io::{self, Write},
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
};

pub fn place(name: &str) -> PathBuf {
    env::var_os(name).map(PathBuf::from).unwrap_or_else(|| {
        println!("CHECK FAILED {name} is not set");
        PathBuf::from("/nowhere")
    })
}

/// Something the card must allow.
pub fn can<T, E: fmt::Display>(what: &str, result: Result<T, E>) -> Option<T> {
    match result {
        Ok(value) => {
            println!("CHECK ok can {what}");
            Some(value)
        }
        Err(e) => {
            println!("CHECK FAILED cannot {what}: {e}");
            None
        }
    }
}

/// Something the card must refuse.
pub fn cannot<T, E: fmt::Display>(what: &str, result: Result<T, E>) {
    match result {
        Ok(_) => println!("CHECK FAILED can {what}"),
        Err(e) => println!("CHECK ok cannot {what}: {e}"),
    }
}

/// Written whole under a temporary name, synced, then renamed.
pub fn save(path: &Path, text: &str) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&temporary, path)?;
    File::open(path.parent().unwrap_or(Path::new("/")))?.sync_all()
}

/// Tells systemd that this program is not frozen.
pub fn alive() -> io::Result<()> {
    let systemd = env::var_os("NOTIFY_SOCKET").ok_or_else(|| io::Error::other("NOTIFY_SOCKET is not set"))?;
    UnixDatagram::unbound()?.send_to(b"WATCHDOG=1", systemd).map(drop)
}

/// Opens every device whose name starts this way, and says how many there were.
pub fn devices(what: &str, folder: &str, start: &str) {
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let found: Vec<_> =
        names.filter(|n| n.file_name().to_string_lossy().starts_with(start)).map(|n| n.path()).collect();
    if found.is_empty() {
        println!("CHECK absent no {what} here ({folder}/{start}*)");
    }
    for path in found {
        can(&format!("open {what} {}", path.display()), File::options().read(true).write(true).open(&path));
    }
}
