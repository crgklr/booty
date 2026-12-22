//! A pretend cabinet: a NetDIMM on a local port, for tests and for building the door without hardware.
//!
//! It follows the same notes as the rest of this crate, so it can show that Booty does what it means to do. It
//! cannot show that a real NetDIMM agrees. Known guesses: how long a memory check takes, what a stubborn game does,
//! and how a cabinet behaves while it restarts.

use crate::{CrcStatus, Packet};
use flate2::Crc;
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

const GAME_RECORD: u32 = 0xffff_0000;
const CRC_CONTROL: u32 = 0xfffe_fff0;
const CRC_STATUS: u32 = 0xfffe_ffe0;
/// Everything from here up is registers, not memory.
const REGISTERS: u32 = 0xf000_0000;

/// What the cabinet is like, and what is wrong with it. Can change at any time.
#[derive(Debug, Clone)]
pub struct Behavior {
    /// 0x0317 is 3.17.
    pub firmware: u16,
    pub memory_megabytes: u16,
    /// Bytes per second it takes in. `None` is as fast as it can.
    pub speed: Option<u64>,
    pub check_time: Duration,
    /// Keeps its game while the power is off.
    pub battery: bool,
    /// Without a key chip, a game stops when nobody resets the timer for this long.
    pub stops_after: Option<Duration>,
    /// Keep the bytes of the game, so they can be read back.
    pub keep_data: bool,
    /// Write down every byte received. See [`Cabinet::recording`].
    pub record: bool,

    /// Accepts connections and answers nothing.
    pub silent: bool,
    /// Sends its answers one byte at a time.
    pub trickle: bool,
    /// Answers a download with one byte at a time, each in a packet of its own, this far apart, and never the last.
    pub drip: Option<Duration>,
    /// Waits this long before it first reads from a connection.
    pub slow_start: Duration,
    /// Drops the connection after this much of a game, this many times.
    pub break_after: u64,
    pub breaks: u32,
    /// The memory check fails this many times.
    pub bad_checks: u32,
    /// A running game does not give way: requests to restart are never answered.
    pub stubborn: bool,
    /// Spoil the answer with this number (counted over the cabinet's life).
    pub spoil: Option<(u32, Spoil)>,
}

impl Default for Behavior {
    fn default() -> Self {
        Behavior {
            firmware: 0x0317,
            memory_megabytes: 512,
            speed: None,
            check_time: Duration::ZERO,
            battery: false,
            stops_after: None,
            keep_data: false,
            record: false,
            silent: false,
            trickle: false,
            drip: None,
            slow_start: Duration::ZERO,
            break_after: 0,
            breaks: 0,
            bad_checks: 0,
            stubborn: false,
            spoil: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spoil {
    /// The number of another kind of packet.
    Kind,
    /// One byte fewer than there should be.
    Short,
    /// One byte more.
    Long,
    /// Half the answer, then the connection closes.
    Cut,
}

/// The game in the cabinet's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Game {
    pub crc: u32,
    pub size: u32,
    pub status: CrcStatus,
    /// Started, passed its check if there was one, and not stopped since.
    pub running: bool,
}

/// One request the cabinet received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub at: Instant,
    pub connection: usize,
    pub kind: u8,
    /// For uploads and downloads.
    pub address: u32,
}

#[derive(Default)]
struct Upload {
    crc: Option<Crc>,
    size: u64,
    whole: bool,
}

struct State {
    behavior: Behavior,
    powered: bool,
    stopping: bool,
    connections: Vec<TcpStream>,
    seen: Vec<Seen>,
    recording: Vec<Vec<u8>>,
    answers: u32,

    host_mode: u8,
    dimm_mode: u8,
    upload: Upload,
    data: Vec<u8>,
    /// What the sender said it sent: checksum and size.
    record: (u32, u32),
    check_disabled: bool,
    /// When the cabinet last started the game now in memory.
    started: Option<Instant>,
    passes: bool,
    timer_reset: Instant,
}

impl State {
    fn new(behavior: Behavior) -> Self {
        State {
            behavior,
            powered: true,
            stopping: false,
            connections: Vec::new(),
            seen: Vec::new(),
            recording: Vec::new(),
            answers: 0,
            host_mode: 0,
            dimm_mode: 0,
            upload: Upload::default(),
            data: Vec::new(),
            record: (0, 0),
            check_disabled: false,
            started: None,
            passes: false,
            timer_reset: Instant::now(),
        }
    }

    fn status(&self) -> CrcStatus {
        if self.record == (0, 0) {
            return CrcStatus::Invalid;
        }
        if self.check_disabled {
            return CrcStatus::Disabled;
        }
        match self.started {
            Some(started) if started.elapsed() >= self.behavior.check_time => {
                if self.passes {
                    CrcStatus::Valid
                } else {
                    CrcStatus::Invalid
                }
            }
            _ => CrcStatus::Checking,
        }
    }

    fn game(&self) -> Option<Game> {
        let (crc, size) = self.record;
        if self.record == (0, 0) {
            return None;
        }
        let status = self.status();
        let in_time = self.behavior.stops_after.is_none_or(|limit| self.timer_reset.elapsed() < limit);
        let running = self.started.is_some() && matches!(status, CrcStatus::Valid | CrcStatus::Disabled) && in_time;
        Some(Game { crc, size, status, running })
    }

    fn start_game(&mut self) {
        self.host_mode = 0;
        self.started = Some(Instant::now());
        self.timer_reset = Instant::now();
        let whole = self.upload.whole
            && (self.upload.crc.as_ref().map(|crc| !crc.sum()), self.upload.size)
                == (Some(self.record.0), u64::from(self.record.1));
        self.passes = whole && self.behavior.bad_checks == 0;
        if self.record != (0, 0) && !self.check_disabled {
            self.behavior.bad_checks = self.behavior.bad_checks.saturating_sub(1);
        }
    }

    fn forget_game(&mut self) {
        self.record = (0, 0);
        self.started = None;
        self.upload = Upload::default();
        self.data = Vec::new();
    }

    fn store(&mut self, address: u32, data: &[u8]) {
        match address {
            GAME_RECORD => {
                self.record = (0, 0);
                self.started = None;
            }
            CRC_CONTROL => self.check_disabled = data.first() == Some(&0xFF),
            REGISTERS.. => {}
            _ => {
                if address == 0 {
                    self.upload = Upload { crc: Some(Crc::new()), size: 0, whole: true };
                }
                // Checksums need the data in order, which is how it always comes.
                self.upload.whole &= u64::from(address) == self.upload.size;
                self.upload.size += data.len() as u64;
                if let Some(crc) = &mut self.upload.crc {
                    crc.update(data);
                }
                if self.behavior.keep_data {
                    let (start, end) = (address as usize, address as usize + data.len());
                    if self.data.len() < end {
                        self.data.resize(end, 0);
                    }
                    self.data[start..end].copy_from_slice(data);
                }
            }
        }
    }

    fn load(&self, address: u32, size: u32) -> Vec<u8> {
        match address {
            CRC_STATUS => (self.status() as u32).to_le_bytes().to_vec(),
            0xffff_0004 => self.record.1.to_le_bytes().to_vec(),
            _ => {
                let start = (address as usize).min(self.data.len());
                let end = start.saturating_add(size as usize).min(self.data.len());
                let mut data = self.data[start..end].to_vec();
                // Nothing real asks for more than this at once.
                data.resize(size.min(1 << 20) as usize, 0);
                data
            }
        }
    }

    /// What to answer. `None` when the cabinet goes quiet instead.
    fn answer(&mut self, request: &Packet) -> Option<Vec<Packet>> {
        let data = &request.data;
        let word = |at: usize| {
            data.get(at..at + 4).map_or(0, |bytes| bytes.iter().rev().fold(0, |value, b| value << 8 | u32::from(*b)))
        };
        let long = |value: u32| value.to_le_bytes().to_vec();
        if self.behavior.silent {
            return None;
        }
        Some(match request.kind {
            0x04 => {
                self.store(word(4), data.get(10..).unwrap_or_default());
                vec![]
            }
            0x05 => {
                let content = self.load(word(0), word(4));
                let count = content.chunks(8192).len();
                let pieces = content.chunks(8192).enumerate().map(|(index, piece)| {
                    let mut body = long(index as u32 + 1);
                    body.extend(long(word(0).wrapping_add(index as u32 * 8192)));
                    body.extend([0, 0]);
                    body.extend(piece);
                    Packet { kind: 0x04, flags: if index + 1 == count { 0x81 } else { 0x80 }, data: body }
                });
                pieces.collect()
            }
            0x07 | 0x08 => {
                if request.kind == 0x07 && self.behavior.stubborn && self.game().is_some_and(|game| game.running) {
                    return None;
                }
                let mode = if request.kind == 0x07 { &mut self.host_mode } else { &mut self.dimm_mode };
                *mode = *mode & (word(0) >> 8) as u8 | word(0) as u8;
                let mode = *mode;
                if request.kind == 0x07 && mode == 1 {
                    // Restarting into "NOW LOADING..." ends the game.
                    self.started = None;
                }
                vec![Packet { kind: request.kind, flags: 0, data: long(u32::from(mode)) }]
            }
            0x0A => {
                self.start_game();
                vec![]
            }
            0x10 => vec![Packet { kind: 0x10, flags: 0, data: [long(1), long(0)].concat() }],
            0x16 => vec![Packet { kind: 0x10, flags: 0, data: [long(1), long(0x0C08_0000)].concat() }],
            0x17 => {
                // A game that has already stopped stays stopped.
                if self.behavior.stops_after.is_none_or(|limit| self.timer_reset.elapsed() < limit) {
                    self.timer_reset = Instant::now();
                }
                vec![]
            }
            0x18 => {
                let megabytes = self.behavior.memory_megabytes;
                // The firmware keeps some of the memory for itself.
                let halves = [12, self.behavior.firmware, megabytes.saturating_sub(megabytes / 16), megabytes];
                let mut body: Vec<u8> = halves.into_iter().flat_map(u16::to_le_bytes).collect();
                body.extend(long(self.record.0));
                vec![Packet { kind: 0x18, flags: 0, data: body }]
            }
            0x19 => {
                self.record = (word(0), word(4));
                vec![]
            }
            _ => vec![],
        })
    }
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
    // Nothing leaves the state half changed, so a panic in another test thread does no harm here.
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs until dropped.
pub struct Cabinet {
    address: SocketAddr,
    state: Shared,
    listener: Option<thread::JoinHandle<()>>,
}

impl Cabinet {
    /// Port 0 picks a free one. See [`Cabinet::address`].
    pub fn start(address: &str, behavior: Behavior) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State::new(behavior)));
        let shared = state.clone();
        let listener = thread::spawn(move || listen(listener, address, &shared));
        Ok(Cabinet { address, state, listener: Some(listener) })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn change(&self, change: impl FnOnce(&mut Behavior)) {
        change(&mut lock(&self.state).behavior);
    }

    /// Switch the cabinet off or on. While off, its port refuses connections.
    pub fn power(&self, on: bool) {
        let mut state = lock(&self.state);
        if state.powered == on {
            return;
        }
        state.powered = on;
        if on {
            // With a battery, the cabinet checks and starts the game it still has.
            state.start_game();
        } else {
            for connection in state.connections.drain(..) {
                // It may have closed on its own already.
                let _ = connection.shutdown(Shutdown::Both);
            }
            if !state.behavior.battery {
                state.forget_game();
            }
        }
    }

    pub fn is_on(&self) -> bool {
        lock(&self.state).powered
    }

    pub fn game(&self) -> Option<Game> {
        lock(&self.state).game()
    }

    /// Bytes of a game taken in since its start.
    pub fn received(&self) -> u64 {
        lock(&self.state).upload.size
    }

    pub fn seen(&self) -> Vec<Seen> {
        lock(&self.state).seen.clone()
    }

    /// Every byte received, by connection.
    pub fn recording(&self) -> Vec<Vec<u8>> {
        lock(&self.state).recording.clone()
    }

    /// Fill the memory and call it a valid, running game.
    pub fn insert_game(&self, data: &[u8]) {
        let mut state = lock(&self.state);
        state.store(0, data);
        let crc = state.upload.crc.as_ref().map_or(0, |crc| !crc.sum());
        state.record = (crc, data.len() as u32);
        state.start_game();
    }
}

impl Drop for Cabinet {
    fn drop(&mut self) {
        self.power(false);
        lock(&self.state).stopping = true;
        if let Some(listener) = self.listener.take() {
            // A panic there has already been printed.
            let _ = listener.join();
        }
    }
}

fn listen(listener: TcpListener, address: SocketAddr, state: &Shared) {
    let mut listener = Some(listener);
    loop {
        let (powered, stopping) = {
            let state = lock(state);
            (state.powered, state.stopping)
        };
        if stopping {
            return;
        }
        if !powered {
            listener = None;
        } else if listener.is_none() {
            listener = TcpListener::bind(address).ok();
        }
        let accepted = listener.as_ref().and_then(|listener| {
            listener.set_nonblocking(true).ok()?;
            listener.accept().ok()
        });
        let Some((stream, _)) = accepted else {
            thread::sleep(Duration::from_millis(2));
            continue;
        };
        let number = {
            let mut state = lock(state);
            // The copy is only for cutting the connection when the power goes.
            state.connections.extend(stream.try_clone());
            state.recording.push(Vec::new());
            state.recording.len() - 1
        };
        // One at a time, in order. The original restarts the cabinet over a new connection right after a send, so a
        // NetDIMM must finish the first before it looks at the second.
        // The other side leaving, in whatever way, is how every connection ends.
        let _ = serve(stream, number, state);
    }
}

fn serve(mut stream: TcpStream, number: usize, state: &Shared) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    thread::sleep(lock(state).behavior.slow_start);
    let result = serve_requests(&mut stream, number, state);
    // The state holds a copy, so dropping this one would not close the connection.
    let _ = stream.shutdown(Shutdown::Both);
    let me = stream.local_addr().ok().zip(stream.peer_addr().ok());
    lock(state).connections.retain(|other| other.local_addr().ok().zip(other.peer_addr().ok()) != me);
    result
}

fn serve_requests(stream: &mut TcpStream, number: usize, state: &Shared) -> io::Result<()> {
    let mut game_bytes = 0;
    loop {
        let mut header = [0; 4];
        read(stream, &mut header, number, state)?;
        let mut request =
            Packet::new(header[3], header[2], &vec![0; usize::from(u16::from_le_bytes([header[0], header[1]]))]);
        read(stream, &mut request.data, number, state)?;
        let address = if matches!(request.kind, 0x04 | 0x05) {
            let at = if request.kind == 0x04 { 4 } else { 0 };
            request.data.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        } else {
            0
        };
        if request.kind == 0x04 && address < REGISTERS {
            game_bytes += request.data.len() as u64;
        }

        let (answers, trickle, spoil) = {
            let mut state = lock(state);
            state.seen.push(Seen { at: Instant::now(), connection: number, kind: request.kind, address });
            if state.behavior.breaks > 0 && game_bytes > state.behavior.break_after {
                state.behavior.breaks -= 1;
                return Ok(());
            }
            let Some(answers) = state.answer(&request) else { continue };
            let first = state.answers;
            state.answers += answers.len() as u32;
            let spoil = state.behavior.spoil.and_then(|(at, spoil)| Some((at.checked_sub(first)? as usize, spoil)));
            (answers, state.behavior.trickle, spoil)
        };
        while request.kind == 0x05
            && let Some(pause) = lock(state).behavior.drip
        {
            stream.write_all(&Packet { kind: 0x04, flags: 0x80, data: vec![0; 11] }.to_wire())?;
            thread::sleep(pause);
        }
        for (index, mut answer) in answers.into_iter().enumerate() {
            let spoil = spoil.filter(|(at, _)| *at == index).map(|(_, spoil)| spoil);
            match spoil {
                Some(Spoil::Kind) => answer.kind ^= 0x20,
                Some(Spoil::Short) => drop(answer.data.pop()),
                Some(Spoil::Long) => answer.data.push(0),
                _ => {}
            }
            let wire = answer.to_wire();
            if spoil == Some(Spoil::Cut) {
                return stream.write_all(&wire[..wire.len() / 2]);
            }
            for piece in wire.chunks(if trickle { 1 } else { wire.len() }) {
                stream.write_all(piece)?;
            }
        }
        if request.kind == 0x09 {
            return Ok(());
        }
    }
}

/// Fill `buffer` at the cabinet's speed, writing down what comes in.
fn read(stream: &mut TcpStream, buffer: &mut [u8], number: usize, state: &Shared) -> io::Result<()> {
    let mut done = 0;
    while done < buffer.len() {
        let end = buffer.len().min(done + 4096);
        let length = stream.read(&mut buffer[done..end])?;
        if length == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let speed = {
            let mut state = lock(state);
            if state.behavior.record {
                state.recording[number].extend(&buffer[done..done + length]);
            }
            state.behavior.speed
        };
        if let Some(speed) = speed {
            thread::sleep(Duration::from_secs_f64(length as f64 / speed.max(1) as f64));
        }
        done += length;
    }
    Ok(())
}
