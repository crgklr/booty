//! What the service knows and decides. No threads, no network and no clock of its own, so every rule can be tested
//! by saying what happens and when.
//!
//! The states follow `netboot/cabinet.py` in DragonMinded's public domain netboot tools (commit 7283a49): wait for
//! the cabinet, look at what it holds, send, check, watch. What differs is what Booty wants: a window to cancel, a
//! limit on retries, and never replacing a game that someone asked for.

use crate::{
    Timing,
    find::is_local,
    job::Outcome,
    record::{Loaded, Record},
};
use booty_netdimm::{CrcStatus, Info};
use booty_proto::{Cabinet, Event, Game, Now, PowerOn, Problem, Request, State, System};
use std::{io, net::Ipv4Addr, time::Duration};

pub type Client = u64;

/// Pings in a row that must agree before the cabinet counts as on or off.
const PINGS_TO_BELIEVE: u32 = 3;

/// The parts of the outside world that decisions depend on.
pub trait World {
    fn save(&mut self, record: &Record) -> io::Result<()>;
    /// The size of the game's file, or why it cannot be sent.
    fn look(&self, game: &Game) -> Result<u64, Problem>;
}

/// What the service must do next, in this order.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    Tell(Client, Event),
    /// Ask the cabinet what it holds, after waiting this long.
    Look(Duration),
    StartJob(Game),
    CancelJob,
    /// Search the cabinet network, but leave this address alone.
    Find(Option<Ipv4Addr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    /// Off, or on and not yet known to Booty.
    Unreachable,
    Empty,
    Starting {
        game: Game,
        by_request: bool,
        until: Duration,
    },
    Working {
        game: Game,
        by_request: bool,
        stage: Stage,
    },
    /// The cabinet is checking the recorded game on its own, after it was switched on.
    Rechecking,
    /// The recorded game is on the cabinet.
    Loaded,
    Failed {
        game: Game,
        problem: Problem,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    Preparing,
    Sending { sent: u64, total: u64, bytes_per_second: u64 },
    Checking,
}

pub struct Core<W> {
    world: W,
    timing: Timing,
    record: Record,
    phase: Phase,
    /// `None` until the first ping comes back.
    up: Option<bool>,
    pings_against: u32,
    /// The cabinet may have been switched on since Booty last knew what it held.
    came_on: bool,
    /// A question to the cabinet is under way.
    looking: bool,
    failed_looks: u32,
    memory: Option<u64>,
    /// When the players are assumed to be gone.
    in_use_until: Option<Duration>,
    in_use_saved: Duration,
    /// The last game that failed, and how many tries in a row.
    failures: Option<(Game, u32)>,
    finding: Vec<Client>,
}

fn runs(cabinet: System, game: System) -> bool {
    match cabinet {
        System::Naomi => matches!(game, System::Naomi | System::Atomiswave),
        System::Naomi2 => matches!(game, System::Naomi | System::Naomi2 | System::Atomiswave),
        System::Atomiswave | System::Triforce | System::Chihiro => cabinet == game,
    }
}

fn other(detail: impl Into<String>) -> Problem {
    Problem::Other { detail: detail.into() }
}

impl<W: World> Core<W> {
    /// `boot` names this start of the computer. When it is a new one, the cabinet was probably switched on along
    /// with it.
    pub fn new(world: W, timing: Timing, mut record: Record, boot: &str, now: Duration) -> Self {
        let came_on = record.boot != boot;
        record.boot = boot.to_owned();
        if record.cabinet.as_ref().is_some_and(|cabinet| local_address(&cabinet.address).is_err()) {
            log::error!("the saved cabinet has an address that is not on a local network");
            record.cabinet = None;
        }
        let in_use_until = record.loaded.as_ref().map(|loaded| now + Duration::from_secs(loaded.in_use_left));
        let mut core = Core {
            world,
            timing,
            record,
            phase: Phase::Unreachable,
            up: None,
            pings_against: 0,
            came_on,
            looking: false,
            failed_looks: 0,
            memory: None,
            in_use_until,
            in_use_saved: now,
            failures: None,
            finding: Vec::new(),
        };
        core.save(now);
        core
    }

    pub fn state(&self, now: Duration) -> State {
        State { cabinet: self.record.cabinet.clone(), power_on: self.record.power_on.clone(), now: self.now(now) }
    }

    fn now(&self, now: Duration) -> Now {
        if self.record.cabinet.is_none() {
            return Now::NoCabinet;
        }
        match &self.phase {
            Phase::Unreachable => Now::Unreachable { last: self.recorded() },
            Phase::Empty => Now::Empty,
            Phase::Starting { game, .. } => Now::Starting { game: game.clone(), replaces: self.recorded() },
            Phase::Working { game, stage, .. } => {
                let game = game.clone();
                match *stage {
                    Stage::Preparing => Now::Preparing { game },
                    Stage::Sending { sent, total, bytes_per_second } => {
                        Now::Sending { game, sent, total, bytes_per_second }
                    }
                    Stage::Checking => Now::Checking { game },
                }
            }
            Phase::Rechecking => self.recorded().map_or(Now::Empty, |game| Now::Checking { game }),
            Phase::Loaded => self
                .recorded()
                .map_or(Now::Empty, |game| Now::Loaded { game, may_be_in_use: self.in_use_left(now) > Duration::ZERO }),
            Phase::Failed { game, problem } => Now::Failed {
                game: game.clone(),
                problem: problem.clone(),
                failures: self.failures.as_ref().map_or(0, |(_, count)| *count),
            },
        }
    }

    /// The game last known to be on the cabinet, unless a send has begun to replace it.
    fn recorded(&self) -> Option<Game> {
        self.record.loaded.as_ref().filter(|_| !self.record.interrupted).map(|loaded| loaded.game.clone())
    }

    pub fn cabinet(&self) -> Option<&Cabinet> {
        self.record.cabinet.as_ref()
    }

    /// A send owns the cabinet, so nothing else may talk to it.
    pub fn is_working(&self) -> bool {
        matches!(self.phase, Phase::Working { .. })
    }

    /// When [`Core::tick`] has something to do next.
    pub fn next_tick(&self, now: Duration) -> Duration {
        match self.phase {
            Phase::Starting { until, .. } => until,
            _ => match self.in_use_until {
                Some(until) if until > now => until.min(self.in_use_saved + self.timing.save_in_use_every),
                _ => now + Duration::from_secs(60),
            },
        }
    }

    fn in_use_left(&self, now: Duration) -> Duration {
        self.in_use_until.map_or(Duration::ZERO, |until| until.saturating_sub(now))
    }

    fn save(&mut self, now: Duration) {
        if let Err(error) = self.try_save(now) {
            // The service goes on with what it knows. Only a power cut would lose it.
            log::error!("could not save the state: {error}");
        }
    }

    fn try_save(&mut self, now: Duration) -> io::Result<()> {
        let left = self.in_use_left(now);
        if let Some(loaded) = &mut self.record.loaded {
            // Rounded up, so the time does not run out by restarting.
            loaded.in_use_left = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        }
        self.in_use_saved = now;
        self.world.save(&self.record)
    }

    /// Change the record for a request. If it cannot be saved, nothing changes.
    fn change(&mut self, now: Duration, change: impl FnOnce(&mut Record)) -> Result<(), Problem> {
        let before = self.record.clone();
        change(&mut self.record);
        self.try_save(now).map_err(|error| {
            self.record = before;
            other(format!("could not save: {error}"))
        })
    }

    pub fn request(&mut self, client: Client, request: Request, now: Duration) -> Vec<Do> {
        let result = match request {
            Request::SetCabinet { cabinet } => self.set_cabinet(cabinet, now),
            Request::Send { game } => self.send(game, now),
            Request::Cancel => self.cancel(now),
            Request::FinishedPlaying => {
                self.in_use_until = None;
                self.save(now);
                Ok(vec![])
            }
            Request::Find => self.find(client),
            Request::SetPowerOn { power_on } => self.set_power_on(power_on, now),
        };
        result.unwrap_or_else(|problem| vec![Do::Tell(client, Event::Refused { problem })])
    }

    fn set_cabinet(&mut self, mut cabinet: Cabinet, now: Duration) -> Result<Vec<Do>, Problem> {
        if self.is_working() {
            return Err(Problem::Busy);
        }
        cabinet.address = local_address(&cabinet.address)?.to_string();
        let moved = self.record.cabinet.as_ref().is_none_or(|old| old.address != cabinet.address);
        self.change(now, |record| {
            record.cabinet = Some(cabinet);
            if moved {
                // What was on the other cabinet says nothing about this one.
                record.loaded = None;
                record.interrupted = false;
                record.resume = None;
            }
        })?;
        if moved {
            self.phase = Phase::Unreachable;
            self.up = None;
            self.pings_against = 0;
            self.looking = false;
            self.failed_looks = 0;
            self.memory = None;
            self.in_use_until = None;
            self.failures = None;
            // It is on because its owner is setting it up, not because it was just switched on.
            self.came_on = false;
        }
        Ok(vec![])
    }

    fn set_power_on(&mut self, power_on: PowerOn, now: Duration) -> Result<Vec<Do>, Problem> {
        if let (PowerOn::Game { game }, Some(cabinet)) = (&power_on, &self.record.cabinet)
            && !runs(cabinet.system, game.system)
        {
            return Err(Problem::WrongSystem { needs: game.system });
        }
        self.change(now, |record| record.power_on = power_on)?;
        Ok(vec![])
    }

    fn find(&mut self, client: Client) -> Result<Vec<Do>, Problem> {
        if self.is_working() {
            return Err(Problem::Busy);
        }
        self.finding.push(client);
        if self.finding.len() > 1 {
            // The search under way answers this one too.
            return Ok(vec![]);
        }
        // Pings already say that this one is there, and a game may be running on it.
        let known = if self.up == Some(true) { self.record.cabinet.as_ref() } else { None };
        Ok(vec![Do::Find(known.and_then(|cabinet| cabinet.address.parse().ok()))])
    }

    pub fn found(&mut self, addresses: &[String]) -> Vec<Do> {
        let tell = |client| Do::Tell(client, Event::Found { addresses: addresses.to_vec() });
        self.finding.drain(..).map(tell).collect()
    }

    /// Everything that can be known before the window, so a send that cannot work never starts.
    fn check(&self, game: &Game) -> Result<(), Problem> {
        let cabinet = self.record.cabinet.as_ref().ok_or(Problem::CannotReach)?;
        if !runs(cabinet.system, game.system) {
            return Err(Problem::WrongSystem { needs: game.system });
        }
        let needs = self.world.look(game)?;
        if self.up != Some(true) {
            return Err(Problem::CannotReach);
        }
        match self.memory {
            Some(has) if needs > has => Err(Problem::TooBig { needs, has }),
            _ => Ok(()),
        }
    }

    fn send(&mut self, game: Game, now: Duration) -> Result<Vec<Do>, Problem> {
        if matches!(self.phase, Phase::Working { .. } | Phase::Starting { .. }) {
            return Err(Problem::Busy);
        }
        self.check(&game)?;
        self.set_resume(None, now);
        self.start(game, true, now);
        Ok(vec![])
    }

    fn start(&mut self, game: Game, by_request: bool, now: Duration) {
        self.phase = Phase::Starting { game, by_request, until: now + self.timing.start_window };
    }

    fn set_resume(&mut self, game: Option<Game>, now: Duration) {
        if self.record.resume != game {
            self.record.resume = game;
            self.save(now);
        }
    }

    fn cancel(&mut self, now: Duration) -> Result<Vec<Do>, Problem> {
        match self.phase {
            Phase::Starting { .. } => Ok(self.settle()),
            // The job says when it has stopped, and what is left on the cabinet.
            Phase::Working { .. } => Ok(vec![Do::CancelJob]),
            // Take the failure off the screen.
            Phase::Failed { .. } => {
                self.set_resume(None, now);
                Ok(self.settle())
            }
            _ => Err(other("there is nothing to cancel")),
        }
    }

    /// Nothing is being sent, so go back to what is on the cabinet.
    fn settle(&mut self) -> Vec<Do> {
        self.phase = match &self.record.loaded {
            _ if self.up != Some(true) => Phase::Unreachable,
            // A send stopped at an unknown point. Only the cabinet can say what it still holds.
            Some(_) if self.record.interrupted => {
                self.phase = Phase::Unreachable;
                return self.look(Duration::ZERO);
            }
            Some(_) => Phase::Loaded,
            None => Phase::Empty,
        };
        vec![]
    }

    fn look(&mut self, after: Duration) -> Vec<Do> {
        if self.looking {
            return vec![];
        }
        self.looking = true;
        vec![Do::Look(after)]
    }

    pub fn ping(&mut self, answered: bool) -> Vec<Do> {
        if self.is_working() {
            return vec![];
        }
        if self.up == Some(answered) {
            self.pings_against = 0;
            return vec![];
        }
        self.pings_against += 1;
        // The very first answer is believed at once. After that, one lost ping means nothing.
        if self.up.is_some() && self.pings_against < PINGS_TO_BELIEVE {
            return vec![];
        }
        self.up = Some(answered);
        self.pings_against = 0;
        if answered {
            self.failed_looks = 0;
            return self.look(Duration::ZERO);
        }
        log::info!("the cabinet stopped answering");
        self.came_on = true;
        if !matches!(self.phase, Phase::Failed { .. } | Phase::Starting { .. }) {
            self.phase = Phase::Unreachable;
        }
        vec![]
    }

    /// The cabinet's answer to [`Do::Look`], or `None` when it gave none.
    pub fn looked(&mut self, info: Option<&Info>, now: Duration) -> Vec<Do> {
        self.looking = false;
        if self.up != Some(true) {
            return vec![];
        }
        if let Some(info) = info {
            self.memory = Some(info.available_game_memory);
        }
        let failed = matches!(self.phase, Phase::Failed { .. });
        if matches!(self.phase, Phase::Starting { .. } | Phase::Working { .. }) || failed && !self.came_on {
            return vec![];
        }
        let Some(info) = info else { return self.no_answer() };

        let held = self.record.loaded.as_ref().filter(|held| held.crc == info.current_game_crc && held.crc != 0);
        let chosen = self.chosen();
        let replace = match (held, &chosen) {
            (None, _) => true,
            // Without a check, nothing says that the game survived the power going off. Send it again if Booty is to
            // load anything at all.
            (Some(_), Some(_)) if self.came_on && info.game_crc_status == CrcStatus::Disabled => true,
            // Power-on loading put it there, and has since been told to load something else.
            (Some(held), Some((game, _))) => self.came_on && !held.by_request && held.game != *game,
            (Some(_), None) => false,
        };
        if !replace {
            match info.game_crc_status {
                CrcStatus::Valid | CrcStatus::Disabled => {
                    self.came_on = false;
                    self.phase = Phase::Loaded;
                    if self.record.interrupted {
                        self.record.interrupted = false;
                        self.save(now);
                    }
                    return vec![];
                }
                CrcStatus::Checking => {
                    self.phase = Phase::Rechecking;
                    return self.look(self.timing.check_every);
                }
                CrcStatus::Invalid | CrcStatus::BadMemory => {}
            }
        }

        if self.record.loaded.take().is_some() || self.record.interrupted {
            self.record.interrupted = false;
            self.in_use_until = None;
            self.save(now);
        }
        self.phase = Phase::Empty;
        if std::mem::take(&mut self.came_on)
            && let Some((game, by_request)) = chosen
        {
            match self.check(&game) {
                Ok(()) => self.start(game, by_request, now),
                Err(problem) => {
                    log::warn!("{:?} cannot be loaded at power-on: {problem:?}", game.title);
                    self.fail(game, problem, 1);
                }
            }
        }
        vec![]
    }

    /// What to load on a cabinet that has just been switched on, and whether someone asked for it.
    fn chosen(&self) -> Option<(Game, bool)> {
        if let Some(game) = &self.record.resume {
            return Some((game.clone(), true));
        }
        match &self.record.power_on {
            PowerOn::Nothing => None,
            PowerOn::LastPlayed => self.record.last_played.clone().map(|game| (game, false)),
            PowerOn::Game { game } => Some((game.clone(), false)),
        }
    }

    /// The cabinet answers pings but not questions. It may be starting, or busy with a game.
    fn no_answer(&mut self) -> Vec<Do> {
        if !self.came_on && self.recorded().is_some() {
            // Only this service restarted. The game it left there is still running.
            self.phase = Phase::Loaded;
            return vec![];
        }
        if !matches!(self.phase, Phase::Failed { .. }) {
            self.phase = Phase::Unreachable;
        }
        // Less and less often, because a running game may be what keeps it from answering.
        let wait = Duration::from_secs(1 << self.failed_looks.min(6));
        self.failed_looks += 1;
        self.look(wait)
    }

    pub fn tick(&mut self, now: Duration) -> Vec<Do> {
        if self.in_use_until.is_some_and(|until| until <= now) {
            self.in_use_until = None;
            self.save(now);
        }
        if self.in_use_until.is_some() && now >= self.in_use_saved + self.timing.save_in_use_every {
            self.save(now);
        }
        match &self.phase {
            Phase::Starting { game, by_request, until } if *until <= now => {
                let (game, by_request) = (game.clone(), *by_request);
                self.phase = Phase::Working { game: game.clone(), by_request, stage: Stage::Preparing };
                vec![Do::StartJob(game)]
            }
            _ => vec![],
        }
    }

    /// The running job is about to end the cabinet's old game.
    pub fn touching(&mut self, now: Duration) {
        self.record.interrupted = true;
        self.save(now);
    }

    pub fn sending(&mut self, sent: u64, total: u64, bytes_per_second: u64) {
        self.set_stage(Stage::Sending { sent, total, bytes_per_second });
    }

    pub fn checking(&mut self) {
        self.set_stage(Stage::Checking);
    }

    fn set_stage(&mut self, new: Stage) {
        if let Phase::Working { stage, .. } = &mut self.phase {
            *stage = new;
        }
    }

    pub fn finished(&mut self, outcome: Outcome, now: Duration) -> Vec<Do> {
        let Phase::Working { game, by_request, .. } = &self.phase else {
            log::error!("a job finished that was not running");
            return vec![];
        };
        let (game, by_request) = (game.clone(), *by_request);
        // The job just spoke to the cabinet or failed to, and knows better than pings from before it.
        self.pings_against = 0;
        match outcome {
            Outcome::Loaded { crc } => {
                self.up = Some(true);
                self.came_on = false;
                self.phase = Phase::Loaded;
                self.failures = None;
                self.in_use_until = Some(now + self.timing.in_use);
                self.record.interrupted = false;
                self.record.resume = None;
                self.record.last_played = Some(game.clone());
                self.record.loaded = Some(Loaded { game, crc, by_request, in_use_left: 0 });
                self.save(now);
                vec![]
            }
            Outcome::Canceled { touched } => {
                if touched {
                    self.record.loaded = None;
                    self.record.interrupted = false;
                    self.in_use_until = None;
                    self.save(now);
                }
                self.settle()
            }
            Outcome::Failed { problem, tries } => {
                if problem == Problem::NeedsPowerCycle {
                    self.set_resume(Some(game.clone()), now);
                }
                self.fail(game, problem, tries);
                vec![]
            }
        }
    }

    fn fail(&mut self, game: Game, problem: Problem, tries: u32) {
        let before = self.failures.take().filter(|(last, _)| *last == game).map_or(0, |(_, count)| count);
        self.failures = Some((game.clone(), before.saturating_add(tries)));
        self.phase = Phase::Failed { game, problem };
    }
}

/// An address this service may talk to. Names are not looked up, because the Pi is never online.
fn local_address(text: &str) -> Result<Ipv4Addr, Problem> {
    match text.trim().parse() {
        Ok(address) if is_local(address) => Ok(address),
        _ => Err(other(format!("{text:?} is not an address on a local network"))),
    }
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
