//! The file to use: got from the web if need be, compared with its checksum, uncompressed.

use crate::{
    Download, Problem, Sha256, Source, Stage,
    grow::{Inside, Kept},
    job::Reporter,
};
use lzma_rust2::XzReader;
use sha2::Digest;
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// Asked for one at a time, so a connection that has died is noticed and little is lost with it.
const PIECE: u64 = 8 << 20;
const PIECE_TIME: Duration = Duration::from_secs(120);
/// No image or update is near this.
const LARGEST: u64 = 16 << 30;
/// More than any image made by `xz -9` needs.
const XZ_MEMORY_KB: u32 = 128 << 10;

/// The file on this computer. What comes from the web is kept in `downloads` under its checksum.
pub(crate) fn get(download: &Download, downloads: &Path, report: &mut Reporter) -> Result<PathBuf, Problem> {
    match &download.from {
        Source::File(path) => Ok(path.clone()),
        Source::Web(address) => fetch(address, &downloads.join(download.sha256.to_string()), true, report),
    }
}

/// A damaged file from the web is not kept, or it would be found again each time.
pub(crate) fn drop_damaged(download: &Download, path: &Path, problem: &Problem) {
    if matches!((&download.from, problem), (Source::Web(_), Problem::FileDamaged)) {
        let _ = fs::remove_file(path);
    }
}

fn fetch(address: &str, whole: &Path, https_only: bool, report: &mut Reporter) -> Result<PathBuf, Problem> {
    if whole.is_file() {
        return Ok(whole.to_path_buf());
    }
    let part = whole.with_extension("part");
    fs::create_dir_all(whole.parent().unwrap_or(Path::new("."))).map_err(on_computer)?;
    let mut file = File::options().append(true).create(true).open(&part).map_err(on_computer)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(https_only)
        .http_status_as_error(false)
        .timeout_global(Some(PIECE_TIME))
        .build()
        .into();
    let mut have = file.metadata().map_err(on_computer)?.len();
    loop {
        let range = format!("bytes={have}-{}", have + PIECE - 1);
        let mut answer = agent.get(address).header("Range", range).call().map_err(|_| Problem::Offline)?;
        let total = match answer.status().as_u16() {
            206 => {
                let range = answer.headers().get("Content-Range").and_then(|range| range.to_str().ok());
                range.and_then(|range| total(range, have)).ok_or(Problem::ServerRefused(206))?
            }
            // Past its end: what is here is of some other file.
            416 => {
                fs::remove_file(&part).map_err(on_computer)?;
                return Err(Problem::FileDamaged);
            }
            other => return Err(Problem::ServerRefused(other)),
        };
        let mut body = answer.body_mut().as_reader().take(PIECE);
        let mut buffer = vec![0; 64 << 10];
        loop {
            report.at(Stage::Downloading, have, total)?;
            let length = body.read(&mut buffer).map_err(|_| Problem::Offline)?;
            if length == 0 {
                break;
            }
            file.write_all(&buffer[..length]).map_err(on_computer)?;
            have += length as u64;
        }
        if have >= total {
            file.sync_all().map_err(on_computer)?;
            fs::rename(&part, whole).map_err(on_computer)?;
            return Ok(whole.to_path_buf());
        }
    }
}

/// The whole length, from `bytes 100-199/1000`, if the piece begins where it was asked to.
fn total(range: &str, from: u64) -> Option<u64> {
    let (piece, total) = range.strip_prefix("bytes ")?.split_once('/')?;
    let start: u64 = piece.split_once('-')?.0.parse().ok()?;
    total.parse().ok().filter(|&total| start == from && from < total && total <= LARGEST)
}

fn on_computer(error: io::Error) -> Problem {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Problem::ComputerFull,
        _ => Problem::FileUnreadable(error.to_string()),
    }
}

fn open(path: &Path) -> Result<File, Problem> {
    File::open(path).map_err(on_computer)
}

/// Compares a file with its checksum.
pub(crate) fn check(path: &Path, sha256: Sha256, report: &mut Reporter) -> Result<(), Problem> {
    let mut file = open(path)?;
    let total = file.metadata().map_err(on_computer)?.len();
    let (mut sum, mut done, mut buffer) = (sha2::Sha256::new(), 0, vec![0; 1 << 20]);
    loop {
        report.at(Stage::CheckingFile, done, total)?;
        let length = file.read(&mut buffer).map_err(on_computer)?;
        if length == 0 {
            break;
        }
        sum.update(&buffer[..length]);
        done += length as u64;
    }
    if sha256.0 == *sum.finalize() { Ok(()) } else { Err(Problem::FileDamaged) }
}

/// What was seen of an image that is not yet meant for any one drive.
pub(crate) struct Looked {
    size: u64,
    sha256: Sha256,
    kept: Kept,
}

impl Looked {
    /// The image as it will be on a drive of this many bytes.
    pub fn on_drive(self, drive: u64) -> Result<Inside, Problem> {
        if drive < self.size {
            return Err(Problem::TooSmall { need: self.size, have: drive });
        }
        Ok(Inside { size: self.size, sha256: self.sha256, changes: self.kept.grow(drive)? })
    }
}

/// Uncompresses an image once without using it, so that a drive is only erased for a file known to be good.
pub(crate) fn look_inside(path: &Path, report: &mut Reporter) -> Result<Looked, Problem> {
    let total = open(path)?.metadata().map_err(on_computer)?.len();
    let mut image = uncompressed(path)?;
    let (mut sum, mut size, mut kept) = (sha2::Sha256::new(), 0, Kept::default());
    let mut buffer = Vec::with_capacity(1 << 20);
    loop {
        // It is the same stage to a person: the bar stays full.
        report.at(Stage::CheckingFile, total, total)?;
        buffer.clear();
        let length = (&mut image).take(1 << 20).read_to_end(&mut buffer).map_err(|_| Problem::FileDamaged)?;
        if length == 0 {
            break;
        }
        sum.update(&buffer);
        kept.look(size, &buffer);
        size += length as u64;
    }
    if size == 0 { Err(Problem::FileDamaged) } else { Ok(Looked { size, sha256: Sha256(sum.finalize().into()), kept }) }
}

pub(crate) fn uncompressed(path: &Path) -> Result<impl Read + use<>, Problem> {
    Ok(XzReader::new_mem_limit(BufReader::with_capacity(1 << 20, open(path)?), true, XZ_MEMORY_KB))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::BufRead,
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    /// Serves `content` with ranges, and hangs up after `limit` bytes of each answer.
    fn serve(content: Vec<u8>, limit: Arc<Mutex<usize>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/booty.img.xz", listener.local_addr().unwrap());
        thread::spawn(move || {
            for client in listener.incoming() {
                let mut client = client.unwrap();
                let mut range = None;
                for line in BufReader::new(client.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(asked) = line.strip_prefix("range: bytes=") {
                        let (from, to) = asked.split_once('-').unwrap();
                        range = Some((from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap()));
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let (from, to) = range.unwrap();
                if from >= content.len() {
                    client.write_all(b"HTTP/1.1 416 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    continue;
                }
                let piece = &content[from..content.len().min(to + 1)];
                let head = format!(
                    "HTTP/1.1 206 Part\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    from + piece.len() - 1,
                    content.len(),
                    piece.len()
                );
                client.write_all(head.as_bytes()).unwrap();
                let limit = *limit.lock().unwrap();
                let _ = client.write_all(&piece[..piece.len().min(limit)]);
            }
        });
        address
    }

    #[test]
    fn a_lost_connection_goes_on_where_it_stopped() {
        let content: Vec<u8> = (0..(PIECE as u32 * 2 + 12_345)).map(|n| (n / 3) as u8).collect();
        let limit = Arc::new(Mutex::new(1_000_000));
        let address = serve(content.clone(), limit.clone());
        let folder = std::env::temp_dir().join(format!("booty-fetch-{}", std::process::id()));
        let whole = folder.join("sum");
        let mut report = Reporter::silent();
        assert_eq!(fetch(&address, &whole, true, &mut report), Err(Problem::Offline), "only https");
        assert_eq!(fetch(&address, &whole, false, &mut report), Err(Problem::Offline));
        let kept = fs::metadata(whole.with_extension("part")).unwrap().len();
        assert_eq!(kept, 1_000_000);
        *limit.lock().unwrap() = usize::MAX;
        assert_eq!(fetch(&address, &whole, false, &mut report), Ok(whole.clone()));
        assert!(fs::read(&whole).unwrap() == content);

        // Left from a longer file.
        let other = folder.join("other");
        fs::write(other.with_extension("part"), vec![0; content.len() + 1]).unwrap();
        assert_eq!(fetch(&address, &other, false, &mut report), Err(Problem::FileDamaged));
        assert_eq!(fetch(&address, &other, false, &mut report), Ok(other));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_the_piece_asked_for_is_taken() {
        assert_eq!(total("bytes 100-199/1000", 100), Some(1000));
        for bad in
            ["bytes 0-99/1000", "bytes 100-199/*", "bytes */1000", "100-199/1000", "bytes 100-199/99999999999999", ""]
        {
            assert_eq!(total(bad, 100), None);
        }
    }

    #[test]
    fn a_damaged_file_is_found() {
        let path = std::env::temp_dir().join(format!("booty-damaged-{}.xz", std::process::id()));
        let mut writer = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
        writer.write_all(&vec![7; 3_000_000]).unwrap();
        let good = writer.finish().unwrap();
        let mut report = Reporter::silent();
        let sum = |bytes: &[u8]| Sha256(sha2::Sha256::digest(bytes).into());
        fs::write(&path, &good).unwrap();
        assert_eq!(check(&path, sum(&good), &mut report), Ok(()));
        let inside = look_inside(&path, &mut report).unwrap();
        assert_eq!((inside.size, inside.sha256), (3_000_000, sum(&vec![7; 3_000_000])));
        assert_eq!(check(&path, sum(b"other"), &mut report), Err(Problem::FileDamaged));
        for bad in [&good[..good.len() / 2], b"not xz at all", b""] {
            fs::write(&path, bad).unwrap();
            assert_eq!(look_inside(&path, &mut report).err(), Some(Problem::FileDamaged));
        }
        fs::remove_file(path).unwrap();
    }
}
