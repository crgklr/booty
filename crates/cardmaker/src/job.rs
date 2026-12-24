//! Long work: what it is given, how it reports, how it is stopped.

use crate::{Card, Drive, Problem, System};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::PathBuf,
    str::FromStr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// A file to use, and what it must be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub from: Source,
    /// Of the file as it is, still compressed. It is checked before the SD card is touched.
    pub sha256: Sha256,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    /// An https address. What has arrived is kept, so a lost connection goes on where it stopped.
    Web(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sha256(pub [u8; 32]);

impl FromStr for Sha256 {
    type Err = Problem;

    /// 64 digits, as in the `.sha256` file beside an image. What follows a space is left out.
    fn from_str(text: &str) -> Result<Self, Problem> {
        let digits = text.split_whitespace().next().unwrap_or_default().as_bytes();
        let mut sum = [0; 32];
        if digits.len() != 64 {
            return Err(Problem::FileDamaged);
        }
        for (byte, pair) in sum.iter_mut().zip(digits.chunks(2)) {
            let digit = |d: u8| char::from(d).to_digit(16).ok_or(Problem::FileDamaged);
            *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
        }
        Ok(Self(sum))
    }
}

impl fmt::Display for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// In this order. Some are left out: a local file is not downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stage {
    Downloading,
    /// The file is compared with its checksum. The SD card has not been touched.
    CheckingFile,
    /// The system may be asking for a password. The SD card has not been touched.
    Asking,
    Writing,
    /// Everything is read back from the SD card.
    CheckingCard,
    /// The computer is opening the finished SD card.
    Opening,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    /// Bytes of this stage. Both are 0 when there is nothing to count.
    pub done: u64,
    pub total: u64,
}

impl Progress {
    /// Of this stage, 0 to 1.
    pub fn share(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.done as f64 / self.total as f64).min(1.0) as f32 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// At the start and end of each stage, and at most ten times a second between.
    Progress(Progress),
    /// Always the last.
    Finished(Result<Card, Problem>),
}

/// Work that is going on. Dropping this does not stop it.
#[must_use = "keep it to be able to cancel"]
pub struct Job {
    canceled: Arc<AtomicBool>,
}

impl Job {
    /// Stops soon, and ends with [`Problem::Canceled`]. An SD card that was being written is empty then: it has to be
    /// made again, and the computer may offer to format it, which does no harm.
    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct Reporter {
    on_event: Box<dyn FnMut(Event) + Send>,
    canceled: Arc<AtomicBool>,
    last: Option<(Progress, Instant)>,
}

impl Reporter {
    pub fn telling(on_event: impl FnMut(Event) + Send + 'static) -> Self {
        Self { on_event: Box::new(on_event), canceled: Arc::default(), last: None }
    }

    /// Tells how far it is, and whether to stop.
    pub fn at(&mut self, stage: Stage, done: u64, total: u64) -> Result<(), Problem> {
        let now = Progress { stage, done, total };
        let due = match self.last {
            Some((last, _)) if last == now => false,
            Some((last, when)) => {
                last.stage != stage || done == 0 || done == total || when.elapsed() >= Duration::from_millis(100)
            }
            None => true,
        };
        if due {
            self.last = Some((now, Instant::now()));
            (self.on_event)(Event::Progress(now));
        }
        if self.canceled.load(Ordering::Relaxed) { Err(Problem::Canceled) } else { Ok(()) }
    }
}

#[cfg(test)]
impl Reporter {
    pub fn silent() -> Self {
        Self { on_event: Box::new(|_| ()), canceled: Default::default(), last: None }
    }
}

pub(crate) fn start(
    on_event: impl FnMut(Event) + Send + 'static,
    work: impl FnOnce(&mut Reporter) -> Result<Card, Problem> + Send + 'static,
) -> Job {
    let canceled = Arc::new(AtomicBool::new(false));
    let mut report = Reporter { on_event: Box::new(on_event), canceled: canceled.clone(), last: None };
    thread::spawn(move || {
        let end = work(&mut report);
        (report.on_event)(Event::Finished(end));
    });
    Job { canceled }
}

/// Looking for changes goes on until this is dropped.
#[must_use = "watching stops when this is dropped"]
pub struct Watch {
    _stop: mpsc::Sender<()>,
}

pub(crate) fn watch(
    system: Arc<dyn System>,
    mut on_change: impl FnMut(Result<Vec<Drive>, Problem>) + Send + 'static,
) -> Watch {
    let (stop, stopped) = mpsc::channel();
    thread::spawn(move || {
        let (mut last, mut last_sign) = (None, None);
        loop {
            let sign = system.sign();
            if sign.is_none() || sign != last_sign {
                last_sign = sign;
                let now = system.drives();
                if last.as_ref() != Some(&now) {
                    on_change(now.clone());
                    last = Some(now);
                }
            }
            if stopped.recv_timeout(Duration::from_secs(1)) != Err(mpsc::RecvTimeoutError::Timeout) {
                return;
            }
        }
    });
    Watch { _stop: stop }
}
