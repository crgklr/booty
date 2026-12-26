//! What someone sends when something went wrong: this app's own log and the one on the SD card, as one file in their
//! Downloads folder. People post it where anyone can read it, so it does not say who they are.

use crate::places;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

const NAME: &str = "Booty report.txt";
/// This start's, and the one before: whoever closes the app after a problem and opens it again still has it.
const LOGS: [&str; 2] = ["log.txt", "log-before.txt"];
/// Far more than a start writes, unless something goes wrong over and over.
const MOST: usize = 2 << 20;

/// Starts the log, which goes to the terminal and to a file.
pub fn start_log() {
    let settings = env_logger::Env::default().default_filter_or("warn,winit=error,booty=info");
    let mut log = env_logger::Builder::from_env(settings);
    if let Ok(file) = new_log(&places::kept()) {
        log.target(env_logger::Target::Pipe(Box::new(Both { file, left: MOST })));
    }
    log.init();
    log::info!(
        target: "booty_companion",
        "Booty app {} on {} {}, {}",
        env!("CARGO_PKG_VERSION"),
        env::consts::OS,
        env::consts::ARCH,
        system()
    );
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        log::error!("{panic}");
        usual(panic);
    }));
}

fn new_log(folder: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(folder)?;
    let _ = fs::rename(folder.join(LOGS[0]), folder.join(LOGS[1]));
    fs::File::create(folder.join(LOGS[0]))
}

struct Both {
    file: fs::File,
    left: usize,
}

impl Write for Both {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        // Neither may be there: a window has no terminal, and a disk can be full.
        let _ = io::stderr().write_all(text);
        if let Some(left) = self.left.checked_sub(text.len()) {
            self.left = left;
            let _ = self.file.write_all(text);
        }
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Which edition of the system this is, as far as that is easy to know.
fn system() -> String {
    let said = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/sw_vers").arg("-productVersion").output().map(|said| said.stdout).unwrap_or_default()
    } else if cfg!(windows) {
        Vec::new()
    } else {
        let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
        let name = text.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="));
        name.unwrap_or_default().trim_matches('"').into()
    };
    String::from_utf8_lossy(&said).trim().to_owned()
}

/// Puts the report in the Downloads folder. `games_drive` is the SD card's, if one is in.
pub fn save(games_drive: Option<&Path>) -> io::Result<PathBuf> {
    let home = env::home_dir().ok_or_else(|| io::Error::other("this computer has no home folder"))?;
    let downloads = dirs::download_dir().filter(|folder| folder.is_dir());
    let file = downloads.unwrap_or_else(|| home.clone()).join(NAME);
    fs::write(&file, write(&places::kept(), games_drive, &home))?;
    Ok(file)
}

fn write(kept: &Path, games_drive: Option<&Path>, home: &Path) -> String {
    let read = |file: PathBuf| fs::read(file).map(|text| String::from_utf8_lossy(&text).into_owned());
    let mut parts =
        vec![("The Booty app", read(kept.join(LOGS[0]))), ("The Booty app, the time before", read(kept.join(LOGS[1])))];
    if let Some(drive) = games_drive {
        parts.push(("The Pi, from the SD card", read(drive.join("Logs").join("Booty log.txt"))));
    }
    let mut report = String::new();
    for (title, text) in parts {
        report += &format!("######## {title}\n\n");
        match text {
            // The Pi's log is filled up to its full size.
            Ok(text) => {
                let lines = text.lines().map(|line| line.trim_end_matches(['\0', ' ', '\r']));
                lines.for_each(|line| report += &format!("{line}\n"));
                report.truncate(report.trim_end().len());
            }
            Err(why) => report += &format!("None: {why}"),
        }
        report += "\n\n";
    }
    if games_drive.is_none() {
        report += "######## No Booty SD card is in this computer\n";
    }
    without_addresses(&without_serials(&without_name(report, home)))
}

/// Takes out the person's name on this computer, which is part of many paths.
fn without_name(text: String, home: &Path) -> String {
    let folder = home.to_string_lossy();
    // Paths are often logged with every backslash doubled.
    let text = text.replace(&folder.replace('\\', "\\\\"), "~").replace(&*folder, "~");
    let Some(name) = home.file_name().map(|name| name.to_string_lossy()) else { return text };
    // Where Linux puts an SD card.
    text.replace(&format!("/media/{name}/"), "/media/~/")
}

/// Takes out the serial numbers of SD cards.
fn without_serials(text: &str) -> String {
    const START: &str = "serial: \"";
    let mut parts = text.split(START);
    let mut kept = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        kept += START;
        kept += part.find('"').map_or(part, |end| &part[end..]);
    }
    kept
}

/// Leaves the maker's half of every network address, such as b8:27:eb:12:34:56.
fn without_addresses(text: &str) -> String {
    let is_address = |part: &[u8]| {
        part.iter().enumerate().all(|(at, byte)| if at % 3 == 2 { *byte == b':' } else { byte.is_ascii_hexdigit() })
    };
    let mut bytes = text.as_bytes().to_vec();
    let mut at = 0;
    while at + 17 <= bytes.len() {
        if is_address(&bytes[at..at + 17]) {
            bytes[at + 9..at + 17].copy_from_slice(b"xx:xx:xx");
            at += 17;
        } else {
            at += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Opens the folder with the file marked, so it can be dragged from there.
#[cfg(target_os = "macos")]
pub fn show(file: &Path) -> io::Result<()> {
    Command::new("/usr/bin/open").arg("-R").arg(file).spawn().map(drop)
}

/// Opens the folder with the file marked, so it can be dragged from there.
#[cfg(windows)]
pub fn show(file: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    // Explorer reads its line itself, with the quotes around the path alone.
    Command::new("explorer").raw_arg(format!("/select,\"{}\"", file.display())).spawn().map(drop)
}

/// Opens the folder with the file marked, so it can be dragged from there.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn show(file: &Path) -> io::Result<()> {
    // Only this marks the file. Not every desktop has it.
    let path: String = file.to_string_lossy().bytes().map(escaped).collect();
    let marked = Command::new("dbus-send")
        .args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1"])
        .arg("org.freedesktop.FileManager1.ShowItems")
        .args([format!("array:string:file://{path}"), "string:".into()])
        .output();
    if marked.is_ok_and(|done| done.status.success()) {
        return Ok(());
    }
    Command::new("xdg-open").arg(file.parent().unwrap_or(file)).spawn().map(drop)
}

/// For an address of a file. A comma would also end it for dbus-send.
#[cfg(not(any(target_os = "macos", windows)))]
fn escaped(byte: u8) -> String {
    if byte.is_ascii_alphanumeric() || b"/._-~".contains(&byte) {
        char::from(byte).into()
    } else {
        format!("%{byte:02X}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_has_both_logs_and_no_name() {
        let folder = env::temp_dir().join(format!("booty-report-{}", std::process::id()));
        let (kept, drive) = (folder.join("kept"), folder.join("drive"));
        fs::create_dir_all(drive.join("Logs")).unwrap();
        drop(new_log(&kept).unwrap());
        fs::write(kept.join(LOGS[0]), "opened /home/pat/Games/a.bin on /run/media/pat/BOOTY GAMES\n").unwrap();
        fs::write(drive.join("Logs/Booty log.txt"), "eth0: b8:27:eb:12:34:56 at 10:07:35\n   \0\0\0   ").unwrap();
        let report = write(&kept, Some(&drive), Path::new("/home/pat"));
        fs::remove_dir_all(folder).unwrap();
        assert!(report.contains("opened ~/Games/a.bin on /run/media/~/BOOTY GAMES"), "{report}");
        assert!(report.contains("eth0: b8:27:eb:xx:xx:xx at 10:07:35\n\n"), "{report}");
        assert!(report.contains("the time before\n\nNone: "), "{report}");
        assert!(!report.contains("pat") && !report.contains('\0'), "{report}");
    }

    #[test]
    fn a_windows_name_is_taken_out_however_it_is_written() {
        let home = Path::new(r"C:\Users\pat");
        assert_eq!(without_name(r#"C:\Users\pat\a "C:\\Users\\pat\\b""#.into(), home), r#"~\a "~\\b""#);
    }

    #[test]
    fn a_serial_number_is_taken_out() {
        assert_eq!(without_serials(r#"a serial: "0x12" b serial: "" c"#), r#"a serial: "" b serial: "" c"#);
    }

    #[test]
    fn without_an_sd_card_it_says_so() {
        assert!(write(Path::new("/nowhere"), None, Path::new("/home/pat")).contains("No Booty SD card is in"));
    }
}
