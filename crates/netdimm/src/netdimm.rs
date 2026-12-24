//! Ported from `netdimm/netdimm.py` in DragonMinded's public domain netboot tools (commit 7283a49).
//! The notes on what each packet does are that author's findings.

use crate::{CrcStatus, Error, Identity, Info, Network, Packet, PeekPoke, Result, Stream, Target, Tcp, Version};
use des::{
    Des,
    cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use flate2::Crc;
use std::{
    env, fmt,
    io::{self, Read, Write},
    ops::ControlFlow,
    time::Duration,
};

/// Games go over in pieces of this size.
const CHUNK: usize = 0x8000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// No single answer may take longer than this, however it trickles in.
const READ_LIMIT: Duration = Duration::from_secs(10);
/// Real answers to one request are at most 32 KB. The original would collect an endless one until memory runs out.
const DOWNLOAD_LIMIT: usize = 16 << 20;

/// Where the NetDIMM keeps the length and checksum of its game.
const GAME_RECORD: u32 = 0xffff_0000;
const GAME_SIZE: u32 = 0xffff_0004;
const CRC_STATUS: u32 = 0xfffe_ffe0;
const CRC_CONTROL: u32 = 0xfffe_fff0;

/// What the original takes as optional arguments.
#[derive(Debug, Clone, Copy, Default)]
pub struct Settings {
    pub version: Option<Version>,
    pub target: Option<Target>,
    /// Seconds to wait for an answer. Without it, `NETDIMM_TIMEOUT_SECONDS` or the target decides.
    pub timeout: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SendOptions<'a> {
    /// Encrypt with this key. Without one the NetDIMM is told to use the data as it is.
    pub key: Option<&'a [u8]>,
    /// Skip the NetDIMM's own check of its memory after the send.
    pub disable_crc_check: bool,
    /// Do not restart the cabinet into its "NOW LOADING..." screen first.
    pub disable_now_loading: bool,
}

/// Gets status text, and whether a line ends after it.
pub type Log = Box<dyn FnMut(&str, bool) + Send>;

enum Link<S> {
    None,
    /// Connecting failed. As in the original, this object then fails every send. Make a new one.
    Dead,
    Open(S),
}

/// One NetDIMM. Each call connects and disconnects, unless it runs inside [`NetDimm::connection`].
pub struct NetDimm<N: Network = Tcp> {
    pub ip: String,
    pub version: Version,
    pub target: Target,
    pub timeout: i64,
    network: N,
    link: Link<N::Stream>,
    log: Option<Log>,
}

/// The checksum the NetDIMM uses, over everything `data` holds.
pub fn crc(data: &mut impl Read) -> io::Result<u32> {
    let mut crc = Crc::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        match data.read(&mut chunk) {
            Ok(0) => return Ok(!crc.sum()),
            Ok(length) => crc.update(&chunk[..length]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// A whole number the way Python's `int()` reads one: spaces around it, a sign, and `_` between digits.
/// Numbers too large to hold become the largest, which no timeout accepts either.
fn python_int(text: &str) -> Option<i64> {
    let text = text.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c));
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.split('_').any(|group| group.is_empty() || !group.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let value = digits
        .bytes()
        .filter(|&b| b != b'_')
        .fold(0i64, |value, digit| value.saturating_mul(10).saturating_add(i64::from(digit - b'0')));
    Some(if negative { -value } else { value })
}

fn default_timeout(target: Target) -> i64 {
    let from_env = env::var("NETDIMM_TIMEOUT_SECONDS").ok().as_deref().and_then(python_int);
    from_env.unwrap_or_else(|| target.default_timeout())
}

/// A timeout within the limits Python puts on one.
fn seconds(timeout: i64) -> Result<Duration> {
    match u64::try_from(timeout) {
        Ok(seconds) if seconds <= i64::MAX as u64 / 1_000_000_000 => Ok(Duration::from_secs(seconds)),
        _ => Err(Error::Connect(io::Error::new(io::ErrorKind::InvalidInput, "timeout out of range"))),
    }
}

fn env_is_set(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn word(data: &[u8], at: usize) -> u32 {
    let mut bytes = [0; 4];
    bytes.copy_from_slice(&data[at..at + 4]);
    u32::from_le_bytes(bytes)
}

fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn percent(done: u64, total: u64) -> u64 {
    ((done as f64 * 100.0) / total as f64) as u64
}

/// Read until `buffer` is full. A source that ends early is an error.
fn fill(source: &mut impl Read, buffer: &mut [u8]) -> Result<()> {
    source.read_exact(buffer).map_err(Error::Source)
}

/// The NetDIMM's encryption: DES, with both the key and the data back to front.
fn encrypt(des: &Des, chunk: &mut [u8]) -> Result<()> {
    chunk.reverse();
    let (blocks, rest) = chunk.as_chunks_mut::<8>();
    if !rest.is_empty() {
        return Err(Error::Unaligned);
    }
    for block in blocks {
        des.encrypt_block(GenericArray::from_mut_slice(block));
    }
    chunk.reverse();
    Ok(())
}

impl NetDimm {
    pub fn new(ip: &str, settings: Settings) -> Self {
        NetDimm::on(Tcp::default(), ip, settings)
    }
}

impl<N: Network> NetDimm<N> {
    /// Like [`NetDimm::new`], over a network of your choice.
    pub fn on(network: N, ip: &str, settings: Settings) -> Self {
        let target = settings.target.unwrap_or(Target::Unknown);
        NetDimm {
            ip: ip.to_owned(),
            version: settings.version.unwrap_or(Version::Unknown),
            target,
            timeout: settings.timeout.unwrap_or_else(|| default_timeout(target)),
            network,
            link: Link::None,
            log: None,
        }
    }

    pub fn with_log(mut self, log: Log) -> Self {
        self.log = Some(log);
        self
    }

    pub(crate) fn now(&self) -> Duration {
        self.network.now()
    }

    /// Hold one connection open across everything `work` does.
    pub fn connection<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if !matches!(self.link, Link::None) {
            return work(self);
        }
        self.connect()?;
        let result = self.startup().and_then(|()| work(self));
        self.link = Link::None;
        result
    }

    fn connect(&mut self) -> Result<()> {
        self.link = Link::Dead;
        // Some systems ignore a timeout changed after connecting, so the original can also wait without limit.
        let alternate = (cfg!(target_os = "macos") || env_is_set("ALTERNATE_TIMEOUT_HANDLING"))
            && !env_is_set("DEFAULT_TIMEOUT_HANDLING");
        if alternate {
            seconds(self.timeout)?;
            self.link = Link::Open(self.network.connect(&self.ip, None).map_err(Error::Connect)?);
            return Ok(());
        }
        let mut stream = self.network.connect(&self.ip, Some(CONNECT_TIMEOUT)).map_err(Error::Connect)?;
        let ready = seconds(self.timeout).and_then(|timeout| stream.set_timeout(timeout).map_err(Error::Connect));
        self.link = Link::Open(stream);
        ready
    }

    pub fn info(&mut self) -> Result<Info> {
        self.connection(|dimm| {
            let info = dimm.get_information()?;
            dimm.version = info.firmware_version;
            Ok(info)
        })
    }

    /// Not in the original: ask only the first question of [`NetDimm::info`], to tell a NetDIMM from anything else
    /// that listens on the same port. The rest of `info` can take long while a game runs.
    pub fn identify(&mut self) -> Result<Identity> {
        self.connection(|dimm| dimm.ask_information().map(|(identity, _)| identity))
    }

    /// Send a game of `total` bytes, read from `data` as it goes. Follow with [`NetDimm::reboot`] to start it.
    ///
    /// `progress` gets the bytes sent and the total before every piece and once at the end. When it breaks, the
    /// send stops with [`Error::Canceled`], and the NetDIMM is left without a valid game.
    /// Returns the checksum the NetDIMM was given.
    pub fn send(
        &mut self,
        data: &mut impl Read,
        total: u64,
        options: SendOptions,
        progress: &mut dyn FnMut(u64, u64) -> ControlFlow<()>,
    ) -> Result<u32> {
        self.connection(|dimm| {
            report(progress, 0, total)?;
            if !options.disable_now_loading {
                // Sega's own tool sleeps 5 seconds after this, while the cabinet restarts. Waiting for the
                // answers has the same effect.
                dimm.set_host_mode(1)?;
            }
            // An empty key counts as none.
            let key = options.key.filter(|key| !key.is_empty());
            dimm.set_key_code(key.unwrap_or(&[0; 8]))?;
            if options.disable_crc_check {
                dimm.disable_crc_check()?;
            } else {
                dimm.enable_crc_check()?;
            }
            dimm.upload_file(data, total, key, progress)
        })
    }

    /// Read the current game back into `out`. `None` when there is no valid game; otherwise its size.
    pub fn receive(&mut self, out: &mut impl Write, progress: &mut dyn FnMut(u64, u64)) -> Result<Option<u64>> {
        self.connection(|dimm| {
            let info = dimm.get_information()?;
            let total = u64::from(info.current_game_size);
            if !matches!(info.game_crc_status, CrcStatus::Valid | CrcStatus::Disabled) || total == 0 {
                return Ok(None);
            }
            progress(0, total);
            let mut address = 0;
            while address < total {
                dimm.print(&format!("{address:08x} {}%\r", percent(address, total)), false);
                let chunk = dimm.download(address, (total - address).min(CHUNK as u64) as u32)?;
                out.write_all(&chunk).map_err(Error::Sink)?;
                address += chunk.len() as u64;
                progress(address, total);
            }
            Ok(Some(address))
        })
    }

    /// Write `data` at `offset` in the NetDIMM's memory.
    pub fn send_chunk(&mut self, offset: u32, data: &[u8]) -> Result<()> {
        self.connection(|dimm| {
            let mut address = u64::from(offset);
            for (index, chunk) in data.chunks(CHUNK).enumerate() {
                let last = (index + 1) * CHUNK >= data.len();
                dimm.upload(index as u32 + 1, address, chunk, last)?;
                address += chunk.len() as u64;
            }
            Ok(())
        })
    }

    pub fn receive_chunk(&mut self, offset: u32, length: u32) -> Result<Vec<u8>> {
        self.connection(|dimm| {
            let mut data = Vec::new();
            while data.len() < length as usize {
                let amount = (length as usize - data.len()).min(CHUNK) as u32;
                data.extend(dimm.download(u64::from(offset) + data.len() as u64, amount)?);
            }
            Ok(data)
        })
    }

    /// Restart the cabinet, which starts the game.
    pub fn reboot(&mut self) -> Result<()> {
        self.connection(|dimm| {
            dimm.restart()?;
            dimm.send_time_limit(10)
        })
    }

    /// Minutes until the NetDIMM stops a game for lack of a key chip.
    pub fn set_time_limit(&mut self, minutes: u32) -> Result<()> {
        self.connection(|dimm| dimm.send_time_limit(minutes))
    }

    /// Forget the current game, so the next restart neither checks nor starts it.
    pub fn wipe_current_game(&mut self) -> Result<()> {
        self.connection(|dimm| dimm.upload(1, u64::from(GAME_RECORD), &[0; 32], false))
    }

    /// Read the memory of the cabinet itself.
    pub fn peek(&mut self, address: u32, size: PeekPoke) -> Result<u32> {
        self.peek_answer(address, size).map(|(_, value)| value)
    }

    /// As [`NetDimm::peek`], with the number that comes before the value. Its meaning is a guess: 0 when nothing was read.
    pub fn peek_answer(&mut self, address: u32, size: PeekPoke) -> Result<(u32, u32)> {
        self.connection(|dimm| {
            // Reading at an address that is not a multiple of the size gives nonsense, at least on NAOMI.
            validate_address(address, size)?;
            let mut request = address.to_le_bytes().to_vec();
            request.extend((size as u32).to_le_bytes());
            dimm.send_packet(0x10, 0, &request)?;
            let answer = dimm.expect(0x10, 8, "peek4")?;
            Ok((word(&answer, 0), word(&answer, 4)))
        })
    }

    /// Write the memory of the cabinet itself.
    pub fn poke(&mut self, address: u32, size: PeekPoke, data: u32) -> Result<()> {
        self.connection(|dimm| {
            validate_address(address, size)?;
            let mut request = address.to_le_bytes().to_vec();
            request.extend((size as u32).to_le_bytes());
            request.extend(data.to_le_bytes());
            dimm.send_packet(0x11, 0, &request)
        })
    }

    fn print(&mut self, text: &str, newline: bool) {
        if let Some(log) = &mut self.log {
            log(text, newline);
        }
    }

    fn read(&mut self, length: usize) -> Result<Vec<u8>> {
        let start = self.now();
        let mut data = vec![0; length];
        let mut done = 0;
        while done < length {
            if self.now().saturating_sub(start) > READ_LIMIT {
                return Err(Error::Receive(io::ErrorKind::TimedOut.into()));
            }
            let read = match &mut self.link {
                Link::None => return Err(Error::NotConnected),
                Link::Dead => Err(io::ErrorKind::NotConnected.into()),
                Link::Open(stream) => stream.read(&mut data[done..]),
            };
            match read {
                // The original asks a closed connection again and again for 10 seconds, then fails the same way.
                Ok(0) => return Err(Error::Receive(io::ErrorKind::UnexpectedEof.into())),
                Ok(length) => done += length,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(Error::Receive(error)),
            }
        }
        Ok(data)
    }

    fn send_packet(&mut self, kind: u8, flags: u8, data: &[u8]) -> Result<()> {
        let wire = Packet::new(kind, flags, data).to_wire();
        match &mut self.link {
            Link::None => Err(Error::NotConnected),
            // What the system tells the original.
            Link::Dead => Err(Error::Send(io::ErrorKind::BrokenPipe.into())),
            // The original can send half a packet when the network is slow, and carry on. This sends all of it.
            Link::Open(stream) => stream.write_all(&wire).map_err(Error::Send),
        }
    }

    fn receive_packet(&mut self) -> Result<Packet> {
        let header = word(&self.read(4)?, 0);
        let data = self.read((header & 0xFFFF) as usize)?;
        Ok(Packet { kind: (header >> 24) as u8, flags: (header >> 16) as u8, data })
    }

    /// The answer to a request, which must have this kind and length. `name` is for the error.
    fn expect(&mut self, kind: u8, length: usize, name: &'static str) -> Result<Vec<u8>> {
        let response = self.receive_packet()?;
        if response.kind != kind {
            return Err(Error::UnexpectedReply(name));
        }
        if response.length() != length {
            return Err(Error::UnexpectedLength(name));
        }
        Ok(response.data)
    }

    fn startup(&mut self) -> Result<()> {
        // Does nothing on firmware 3.17. Sega's own tool sends it, and a NetDIMM accepting it is a good sign.
        self.send_packet(0x01, 0, &[])
    }

    fn host_control_read(&mut self) -> Result<u32> {
        self.send_packet(0x16, 0, &[])?;
        // The firmware answers this with the number of a peek.
        Ok(word(&self.expect(0x10, 8, "control read")?, 4))
    }

    /// Clear all but `mask` of the mode, then set `set`. Returns the resulting mode.
    fn exchange_mode(&mut self, kind: u8, mask: u8, set: u8, name: &'static str) -> Result<u8> {
        self.send_packet(kind, 0, &(u32::from(mask) << 8 | u32::from(set)).to_le_bytes())?;
        // Only the bottom byte of the answer means anything.
        Ok(self.expect(kind, 4, name)?[0])
    }

    /// 1 asks the cabinet to restart into "NOW LOADING...".
    pub fn set_host_mode(&mut self, mode: u8) -> Result<()> {
        self.exchange_mode(0x07, 0, mode, "set host mode").map(drop)
    }

    /// Only inside [`NetDimm::connection`]. Seen so far:
    /// 0 checking the network or memory, or running a game; 1 restarting into "NOW LOADING..."; 2 showing it, with
    /// no transfer yet; 10 transfer begun and restarting; 20 transfer going on.
    pub fn host_mode(&mut self) -> Result<u8> {
        self.exchange_mode(0x07, 0xFF, 0, "set host mode")
    }

    /// Only inside [`NetDimm::connection`]. The mode is kept through a power cycle and has no known effect.
    pub fn set_dimm_mode(&mut self, mode: u8) -> Result<()> {
        self.exchange_mode(0x08, 0, mode, "set dimm mode").map(drop)
    }

    /// Only inside [`NetDimm::connection`].
    pub fn dimm_mode(&mut self) -> Result<u8> {
        self.exchange_mode(0x08, 0xFF, 0, "set dimm mode")
    }

    fn set_key_code(&mut self, key: &[u8]) -> Result<()> {
        if key.len() != 8 {
            return Err(Error::KeyLength);
        }
        self.send_packet(0x7F, 0, key)
    }

    fn upload(&mut self, sequence: u32, address: u64, data: &[u8], last: bool) -> Result<()> {
        let address = u32::try_from(address).map_err(|_| Error::OutOfRange)?;
        // Firmware 3.17 reads neither the sequence number nor the last two bytes of this header.
        let mut packet = Vec::with_capacity(10 + data.len());
        packet.extend(sequence.to_le_bytes());
        packet.extend(address.to_le_bytes());
        packet.extend([0, 0]);
        packet.extend(data);
        self.send_packet(0x04, if last { 0x81 } else { 0x80 }, &packet)
    }

    /// Read the NetDIMM's memory or its registers.
    fn download(&mut self, address: u64, size: u32) -> Result<Vec<u8>> {
        let address = u32::try_from(address).map_err(|_| Error::OutOfRange)?;
        let mut request = address.to_le_bytes().to_vec();
        request.extend(size.to_le_bytes());
        self.send_packet(0x05, 0, &request)?;

        // The answer comes in pieces of up to 8 KB, always in order.
        let mut data = Vec::new();
        loop {
            let chunk = self.receive_packet()?;
            // The firmware answers with the number of an upload.
            if chunk.kind != 0x04 {
                return Err(Error::UnexpectedReply("download"));
            }
            if chunk.length() <= 10 {
                return Err(Error::UnexpectedLength("download"));
            }
            data.extend(&chunk.data[10..]);
            if chunk.flags & 1 != 0 {
                return Ok(data);
            }
            if data.len() > DOWNLOAD_LIMIT {
                return Err(Error::TooMuchData);
            }
        }
    }

    fn register(&mut self, address: u32) -> Result<u32> {
        let data = self.download(u64::from(address), 4)?;
        if data.len() != 4 {
            return Err(Error::RegisterSize(data.len()));
        }
        Ok(word(&data, 0))
    }

    fn disable_crc_check(&mut self) -> Result<()> {
        let mut control = [0xFF; 16];
        control[8..].fill(0);
        self.upload(1, u64::from(CRC_CONTROL), &control, true)
    }

    fn enable_crc_check(&mut self) -> Result<()> {
        self.upload(1, u64::from(CRC_CONTROL), &[0; 16], true)
    }

    /// Who is there, and the checksum of its game.
    fn ask_information(&mut self) -> Result<(Identity, u32)> {
        self.send_packet(0x18, 0, &[])?;
        // The first two bytes have always been 0x0C. Perhaps a protocol version.
        let answer = self.expect(0x18, 12, "get info")?;
        let identity = Identity {
            firmware_version: Version::from_wire(half(&answer, 2)),
            available_game_memory: u64::from(half(&answer, 4)) << 20,
            memory_size: half(&answer, 6),
        };
        Ok((identity, word(&answer, 8)))
    }

    fn get_information(&mut self) -> Result<Info> {
        let (identity, crc) = self.ask_information()?;

        let mut game_crc_status = match self.register(CRC_STATUS)? {
            0 | 1 => CrcStatus::Checking,
            2 => CrcStatus::Valid,
            3 => CrcStatus::Invalid,
            4 => CrcStatus::BadMemory,
            5 => CrcStatus::Disabled,
            other => return Err(Error::UnexpectedCrcStatus(other)),
        };
        let current_game_size = self.register(GAME_SIZE)?;
        if current_game_size == 0 && crc == 0 && game_crc_status == CrcStatus::Valid {
            // The record was wiped and the transfer after it never finished.
            game_crc_status = CrcStatus::Invalid;
        }
        Ok(Info {
            current_game_crc: crc,
            current_game_size,
            game_crc_status,
            memory_size: identity.memory_size,
            firmware_version: identity.firmware_version,
            available_game_memory: identity.available_game_memory,
            control_address: self.host_control_read()?,
        })
    }

    fn set_information(&mut self, crc: u32, length: u64) -> Result<()> {
        let length = u32::try_from(length).map_err(|_| Error::OutOfRange)?;
        // Sega's tools differ on whether to send the last number. Nobody knows what it is for.
        let mut record = crc.to_le_bytes().to_vec();
        record.extend(length.to_le_bytes());
        record.extend([0; 4]);
        self.send_packet(0x19, 0, &record)
    }

    fn upload_file(
        &mut self,
        data: &mut impl Read,
        total: u64,
        key: Option<&[u8]>,
        progress: &mut dyn FnMut(u64, u64) -> ControlFlow<()>,
    ) -> Result<u32> {
        let des = match key {
            Some(key) => {
                let reversed: Vec<u8> = key.iter().rev().copied().collect();
                Some(Des::new_from_slice(&reversed).map_err(|_| Error::KeyLength)?)
            }
            None => None,
        };
        // Wipe the record first, so an interrupted send is never taken for a valid game.
        self.upload(1, u64::from(GAME_RECORD), &[0; 32], false)?;

        let mut crc = Crc::new();
        let mut address = 0u64;
        let mut sequence = 2u32;
        let mut buffer = vec![0; CHUNK];
        while address < total {
            self.print(&format!("{address:08x} {}%\r", percent(address, total)), false);
            report(progress, address, total)?;
            let chunk = &mut buffer[..(total - address).min(CHUNK as u64) as usize];
            fill(data, chunk)?;
            if let Some(des) = &des {
                encrypt(des, chunk)?;
            }
            crc.update(chunk);
            let next = address + chunk.len() as u64;
            self.upload(sequence, address, chunk, next == total)?;
            address = next;
            sequence += 1;
        }
        report(progress, address, total)?;
        let crc = !crc.sum();
        self.print(&format!("length: {address:08x}"), true);
        self.set_information(crc, address)?;
        Ok(crc)
    }

    /// Only inside [`NetDimm::connection`]. The NetDIMM closes the connection and accepts no more until it is
    /// restarted. Nobody knows a use for this.
    pub fn close(&mut self) -> Result<()> {
        self.send_packet(0x09, 0, &[])
    }

    fn restart(&mut self) -> Result<()> {
        self.send_packet(0x0A, 0, &[])
    }

    fn send_time_limit(&mut self, minutes: u32) -> Result<()> {
        // Firmware 3.17 takes values below 10 as minutes and anything else as its default of one.
        self.send_packet(0x17, 0, &minutes.to_le_bytes())
    }
}

fn report(progress: &mut dyn FnMut(u64, u64) -> ControlFlow<()>, done: u64, total: u64) -> Result<()> {
    match progress(done, total) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(Error::Canceled),
    }
}

fn validate_address(address: u32, size: PeekPoke) -> Result<()> {
    match size {
        PeekPoke::Short if address & 1 != 0 => Err(Error::Misaligned("SHORT")),
        PeekPoke::Long if address & 3 != 0 => Err(Error::Misaligned("LONG")),
        _ => Ok(()),
    }
}

/// The same text as the original's `repr`.
impl<N: Network> fmt::Debug for NetDimm<N> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let version = match self.version {
            Version::Unknown => "UNKNOWN".to_owned(),
            version => version.value().replace('.', "_"),
        };
        write!(
            f,
            "NetDimm(ip='{}', version=<NetDimmVersionEnum.VERSION_{version}: '{}'>, \
             target=<NetDimmTargetEnum.TARGET_{}: '{}'>, timeout={})",
            self.ip,
            self.version.value(),
            self.target.value().to_uppercase(),
            self.target.value(),
            self.timeout
        )
    }
}
