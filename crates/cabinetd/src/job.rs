//! One send from start to finish, on its own thread: prepare, send, restart, check. Knows nothing of requests or
//! screens; it only reports what happens.

use crate::{Config, bios, inside, link::Patient, prepare::Image};
use booty_netdimm::{CrcStatus, Error, Info, NetDimm, PeekPoke, SendOptions, Settings, Target};
use booty_proto::{Cabinet, Game, Problem, System};
use std::{
    collections::VecDeque,
    error::Error as _,
    io,
    ops::{ControlFlow, Range},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

/// One automatic retry, then the owner decides.
const TRIES: u32 = 2;
/// Seconds to wait for answers to short questions.
const SHORT_TIMEOUT: i64 = 5;
/// Speed is measured over this long, so it follows changes but does not jump about.
const SPEED_WINDOW: Duration = Duration::from_secs(5);
/// The first megabytes only fill buffers on this computer, which says nothing about the cabinet.
const SPEED_UNKNOWN_FOR: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum JobEvent {
    /// The cabinet's old game is about to be lost. Work goes on once this has been answered.
    Touching(SyncSender<()>),
    Sending {
        sent: u64,
        total: u64,
        bytes_per_second: u64,
    },
    /// Everything is sent, and the cabinet restarts and checks its memory.
    Checking,
    Finished(Outcome),
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Loaded {
        crc: u32,
    },
    /// `touched`: the old game is gone.
    Canceled {
        touched: bool,
    },
    Failed {
        problem: Problem,
        tries: u32,
    },
}

pub struct Job {
    pub cabinet: Cabinet,
    pub game: Game,
    pub config: Arc<Config>,
    pub canceled: Arc<AtomicBool>,
}

/// Why one try ended.
enum Stop {
    Canceled,
    /// Trying again may help.
    Retry(Problem),
    /// The same, and it did not get as far as the first byte of the game. The cabinet may still be restarting.
    NotReady(Problem),
    /// It will not.
    Final(Problem),
}

/// For one connection only. As in the original, a `NetDimm` that once failed to connect never works again.
fn connect(cabinet: &Cabinet, network: Patient, timeout: Option<i64>) -> NetDimm<Patient> {
    let target = match cabinet.system {
        System::Naomi | System::Naomi2 | System::Atomiswave => Target::Naomi,
        System::Triforce => Target::Triforce,
        System::Chihiro => Target::Chihiro,
    };
    NetDimm::on(network, &cabinet.address, Settings { target: Some(target), timeout, version: None })
}

/// A connection for one question, which ends in time whatever the cabinet does.
fn question(cabinet: &Cabinet, config: &Config, canceled: Option<&Arc<AtomicBool>>) -> NetDimm<Patient> {
    connect(cabinet, Patient::new(config.port, Some(config.timing.question_limit), canceled), Some(SHORT_TIMEOUT))
}

/// The timer that stops a game when there is no key chip.
pub fn reset_timer(cabinet: &Cabinet, config: &Config) {
    if let Err(error) = question(cabinet, config, None).set_time_limit(10) {
        log::warn!("could not reset the security timer: {error}");
    }
}

pub fn ask(cabinet: &Cabinet, config: &Config, canceled: Option<&Arc<AtomicBool>>) -> booty_netdimm::Result<Info> {
    question(cabinet, config, canceled).info()
}

fn with_cause(error: &Error) -> String {
    error.source().map_or_else(|| error.to_string(), |cause| format!("{error}: {cause}"))
}

struct Speed {
    started: Instant,
    /// When, and how much had been sent.
    samples: VecDeque<(Instant, u64)>,
}

impl Speed {
    fn new() -> Self {
        Speed { started: Instant::now(), samples: VecDeque::new() }
    }

    /// Bytes per second, or 0 while it is too early to tell.
    fn at(&mut self, sent: u64) -> u64 {
        let now = Instant::now();
        while self.samples.front().is_some_and(|(at, _)| now - *at > SPEED_WINDOW) {
            self.samples.pop_front();
        }
        self.samples.push_back((now, sent));
        let Some((at, before)) = self.samples.front() else { return 0 };
        let time = (now - *at).as_secs_f64();
        if self.started.elapsed() < SPEED_UNKNOWN_FOR || time <= 0.0 {
            return 0;
        }
        (sent.saturating_sub(*before) as f64 / time) as u64
    }
}

impl Job {
    pub fn run(&self, report: &dyn Fn(JobEvent)) {
        let (title, cabinet, start) = (&self.game.title, &self.cabinet, Instant::now());
        log::info!(
            "{title:?}: loading {} on {:?} {} (region {:?}, key chip {}, memory check {})",
            self.game.file.display(),
            cabinet.system,
            cabinet.address,
            cabinet.region,
            if cabinet.key_chip { "yes" } else { "no" },
            if cabinet.skip_memory_check { "off" } else { "on" },
        );
        let outcome = self.outcome(report);
        log::info!("{title:?}: {outcome:X?} after {:.1} s", start.elapsed().as_secs_f64());
        let is_loaded = matches!(outcome, Outcome::Loaded { .. });
        report(JobEvent::Finished(outcome));
        if is_loaded && self.config.look_inside {
            self.look_inside();
        }
    }

    /// Asks the running game what it made of its options, until another game is loaded. For the log only.
    fn look_inside(&self) {
        let title = &self.game.title;
        for wait in &self.config.timing.look_inside_after {
            if self.wait(*wait).is_err() {
                return;
            }
            match self.question().info() {
                Ok(info) => log::info!("{title:?}: running, the NetDIMM says {info:X?}"),
                Err(error) => log::info!("{title:?}: running, no answer from the NetDIMM: {}", with_cause(&error)),
            }
            for value in inside::values(self.game.id) {
                if self.is_canceled() {
                    return;
                }
                match self.question().peek_answer(value.at, value.size) {
                    Ok((status, is)) => log::info!(
                        "{title:?}: in the game, {} is {is:X}, usually {:X} (status {status})",
                        value.name,
                        value.usual
                    ),
                    Err(error) => {
                        // A game that does not answer one question will not answer the next.
                        log::info!("{title:?}: the game does not say {}: {}", value.name, with_cause(&error));
                        break;
                    }
                }
            }
        }
        self.look_at_bios();
    }

    /// Reads the board's BIOS chip through the running game: first what tells the most, then all of it.
    fn look_at_bios(&self) {
        let title = &self.game.title;
        for (name, place) in bios::TELLING {
            let Some(data) = self.read_bios(place) else { return };
            log::info!("{title:?}: BIOS {name}: {:?} {data:02X?}", bios::readable(&data));
            if name == "copyright line" {
                log::info!("{title:?}: BIOS is region free: {}", bios::is_region_free(&data));
            }
        }
        let start = Instant::now();
        let Some(chip) = self.read_bios(0..self.config.timing.bios_bytes) else { return };
        log::info!("{title:?}: BIOS read in {:.0} s: {}", start.elapsed().as_secs_f64(), bios::describe(&chip));
        for text in bios::texts(&chip) {
            log::info!("{title:?}: BIOS says {text:?}");
        }
    }

    /// `None` when another game is sent, or this one does not answer.
    fn read_bios(&self, place: Range<u32>) -> Option<Vec<u8>> {
        let title = &self.game.title;
        let mut data = Vec::with_capacity(place.len());
        for from in place.clone().step_by(bios::PIECE as usize) {
            let piece = from..place.end.min(from + bios::PIECE);
            let read = self.question().connection(|dimm| {
                piece
                    .step_by(4)
                    .map(|at| dimm.peek_answer(bios::START + at, PeekPoke::Long))
                    .collect::<Result<Vec<_>, _>>()
            });
            match read {
                Ok(_) if self.is_canceled() => return None,
                Ok(words) if words.iter().all(|(status, _)| *status != 0) => {
                    data.extend(words.iter().flat_map(|(_, word)| word.to_le_bytes()));
                }
                Ok(_) => {
                    log::info!("{title:?}: BIOS cannot be read at {from:X}: the game says it read nothing");
                    return None;
                }
                Err(error) => {
                    if !self.is_canceled() {
                        log::info!("{title:?}: BIOS cannot be read at {from:X}: {}", with_cause(&error));
                    }
                    return None;
                }
            }
        }
        Some(data)
    }

    fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Relaxed)
    }

    fn question(&self) -> NetDimm<Patient> {
        question(&self.cabinet, &self.config, Some(&self.canceled))
    }

    /// Sleep, unless someone cancels.
    fn wait(&self, time: Duration) -> Result<(), Stop> {
        let end = Instant::now() + time;
        loop {
            if self.is_canceled() {
                return Err(Stop::Canceled);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            thread::sleep(left.min(Duration::from_millis(50)));
        }
    }

    fn outcome(&self, report: &dyn Fn(JobEvent)) -> Outcome {
        let mut image = match self.config.prepare.prepare(&self.game, &self.cabinet, &self.canceled) {
            _ if self.is_canceled() => return Outcome::Canceled { touched: false },
            Ok(image) => image,
            Err(problem) => return Outcome::Failed { problem, tries: 1 },
        };
        let timing = &self.config.timing;
        let (mut touched, mut tries, mut comeback_end) = (false, 1, None::<Instant>);
        loop {
            let result = self.try_once(image.as_mut(), &mut touched, report);
            let (problem, is_ready) = match result {
                Ok(crc) => return Outcome::Loaded { crc },
                // Whatever it ended with, the cancel is why.
                Err(_) if self.is_canceled() => return Outcome::Canceled { touched },
                Err(Stop::Canceled) => return Outcome::Canceled { touched },
                Err(Stop::Final(problem)) => return Outcome::Failed { problem, tries },
                Err(Stop::Retry(problem)) => (problem, true),
                Err(Stop::NotReady(problem)) => (problem, false),
            };
            let pause = match comeback_end {
                None => {
                    log::warn!("try {tries} of {TRIES} for {:?} failed: {problem:?}", self.game.title);
                    comeback_end = Some(Instant::now() + timing.comeback_limit);
                    tries += 1;
                    timing.retry_pause
                }
                // Still the second try: a cabinet that restarts refuses for a while.
                Some(end) if !is_ready && Instant::now() < end => timing.check_every,
                Some(_) => return Outcome::Failed { problem, tries },
            };
            if touched {
                // What was sent before no longer counts.
                report(JobEvent::Sending { sent: 0, total: image.size(), bytes_per_second: 0 });
            }
            if self.wait(pause).is_err() {
                return Outcome::Canceled { touched };
            }
        }
    }

    fn try_once(&self, image: &mut dyn Image, touched: &mut bool, report: &dyn Fn(JobEvent)) -> Result<u32, Stop> {
        let total = image.size();
        let identity = self.question().identify().map_err(|error| {
            log::warn!("the cabinet does not say what it is: {}", with_cause(&error));
            Stop::NotReady(Problem::CannotReach)
        })?;
        let has = identity.available_game_memory;
        log::info!("the cabinet: {identity:?}; the game is {total} bytes");
        if total > has {
            return Err(Stop::Final(Problem::TooBig { needs: total, has }));
        }

        let start = Instant::now();
        let crc = self.send(image, total, touched, report)?;
        let seconds = start.elapsed().as_secs_f64();
        log::info!("sent in {seconds:.1} s, {:.1} MB/s, sum {crc:X}", total as f64 / 1e6 / seconds.max(0.001));
        report(JobEvent::Checking);
        self.restart()?;
        if !self.cabinet.skip_memory_check {
            let start = Instant::now();
            self.check(crc)?;
            log::info!("the cabinet's memory check passed in {:.1} s", start.elapsed().as_secs_f64());
        }
        Ok(crc)
    }

    fn send(
        &self,
        image: &mut dyn Image,
        total: u64,
        touched: &mut bool,
        report: &dyn Fn(JobEvent),
    ) -> Result<u32, Stop> {
        let mut data = image.open().map_err(|error| Stop::Final(crate::prepare::file_problem(&error)))?;
        let options = SendOptions { disable_crc_check: self.cabinet.skip_memory_check, ..Default::default() };
        let (mut calls, mut speed, mut last_report) = (0u32, Speed::new(), None::<Instant>);
        let mut progress = |sent, total| {
            if self.is_canceled() {
                return ControlFlow::Break(());
            }
            calls += 1;
            if calls == 1 && !*touched {
                // Right after this the cabinet restarts and its game is gone, so that is saved first.
                let (answer, saved) = sync_channel(1);
                report(JobEvent::Touching(answer));
                // No answer means the service is ending. Then the send must not begin.
                if saved.recv().is_err() {
                    return ControlFlow::Break(());
                }
                *touched = true;
            }
            let bytes_per_second = speed.at(sent);
            if sent == total || last_report.is_none_or(|at| at.elapsed() >= self.config.timing.report_every) {
                last_report = Some(Instant::now());
                report(JobEvent::Sending { sent, total, bytes_per_second });
            }
            ControlFlow::Continue(())
        };
        let network = Patient::new(self.config.port, None, Some(&self.canceled));
        let mut dimm = connect(&self.cabinet, network, self.config.send_timeout);
        let result = dimm.send(&mut data, total, options, &mut progress);
        result.map_err(|error| {
            log::warn!("the send stopped: {}", with_cause(&error));
            match error {
                Error::Canceled => Stop::Canceled,
                Error::Connect(_) => Stop::NotReady(Problem::CannotReach),
                Error::Source(error) => Stop::Final(match error.kind() {
                    io::ErrorKind::NotFound => Problem::FileMissing,
                    _ => Problem::FileDamaged,
                }),
                // It just told us who it is, and yet does not follow the request to restart, which comes before
                // the first byte of the game.
                _ if calls == 1 => Stop::NotReady(Problem::NeedsPowerCycle),
                _ => Stop::Retry(Problem::ConnectionLost),
            }
        })
    }

    /// Start the game. The cabinet may still be taking in the last of it, so this keeps trying for a while.
    fn restart(&self) -> Result<(), Stop> {
        let start = Instant::now();
        loop {
            match self.question().reboot() {
                Ok(()) => return Ok(()),
                Err(error) if !self.is_canceled() && start.elapsed() > self.config.timing.restart_limit => {
                    log::warn!("the cabinet cannot be restarted: {}", with_cause(&error));
                    return Err(Stop::Retry(Problem::ConnectionLost));
                }
                Err(_) => self.cancelable(self.config.timing.check_every)?,
            }
        }
    }

    /// Wait. When canceled, take the sent game off the cabinet again.
    fn cancelable(&self, time: Duration) -> Result<(), Stop> {
        self.wait(time).inspect_err(|_| {
            let dimm = || question(&self.cabinet, &self.config, None);
            let wiped = dimm().wipe_current_game().and_then(|()| dimm().reboot());
            if let Err(error) = wiped {
                log::warn!("could not take the canceled game off the cabinet: {}", with_cause(&error));
            }
        })
    }

    /// Wait for the cabinet's own check of its memory, and compare what it holds with what was sent.
    fn check(&self, crc: u32) -> Result<(), Stop> {
        let timing = &self.config.timing;
        let start = Instant::now();
        let (mut last_answer, mut last_reset) = (start, start);
        loop {
            self.cancelable(timing.check_every)?;
            if !self.cabinet.key_chip && last_reset.elapsed() >= timing.reset_timer_every {
                last_reset = Instant::now();
                reset_timer(&self.cabinet, &self.config);
            }
            match ask(&self.cabinet, &self.config, Some(&self.canceled)) {
                Ok(info) => {
                    last_answer = Instant::now();
                    if !matches!(info.game_crc_status, CrcStatus::Checking | CrcStatus::Valid)
                        || info.game_crc_status == CrcStatus::Valid && info.current_game_crc != crc
                    {
                        let seconds = start.elapsed().as_secs_f64();
                        log::warn!("the memory check failed after {seconds:.1} s: sent sum {crc:X}, now {info:X?}");
                    }
                    match info.game_crc_status {
                        CrcStatus::Valid if info.current_game_crc == crc => return Ok(()),
                        CrcStatus::Checking => {}
                        CrcStatus::BadMemory => return Err(Stop::Final(Problem::MemoryCheckFailed)),
                        // Disabled cannot be: the check was asked for. Then nothing vouches for the game.
                        CrcStatus::Valid | CrcStatus::Invalid | CrcStatus::Disabled => {
                            return Err(Stop::Retry(Problem::MemoryCheckFailed));
                        }
                    }
                }
                // It answers late or not at all while it restarts.
                Err(error) => log::debug!("no answer during the memory check: {error}"),
            }
            if self.is_canceled() {
                continue;
            }
            if last_answer.elapsed() > timing.check_silence {
                log::warn!("the cabinet went silent during the memory check");
                return Err(Stop::Retry(Problem::ConnectionLost));
            }
            if start.elapsed() > timing.check_limit {
                log::warn!("the memory check took too long");
                return Err(Stop::Retry(Problem::MemoryCheckFailed));
            }
        }
    }
}
