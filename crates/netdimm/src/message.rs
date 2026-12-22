//! Talking to a homebrew program on the cabinet, through a few of its memory registers.
//! Ported from `netdimm/message.py` in DragonMinded's public domain netboot tools (commit 7283a49).

use crate::{Error, NetDimm, Network, PeekPoke, Result};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

pub const MAX_PACKET_LENGTH: usize = (0xFF - 2) * 3;
pub const MAX_READ_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_EMPTY_READS: u32 = 10;
/// Defined by the original, which never uses it.
pub const MAX_FAILED_WRITES: u32 = 10;
pub const DATA_REGISTER: u32 = 0xC0DE10;
pub const SEND_STATUS_REGISTER: u32 = 0xC0DE20;
pub const RECV_STATUS_REGISTER: u32 = 0xC0DE30;
pub const CONFIG_REGISTER: u32 = 0xC0DE40;
pub const SCRATCH1_REGISTER: u32 = 0xC0DE50;
pub const SCRATCH2_REGISTER: u32 = 0xC0DE60;

pub const SEND_STATUS_REGISTER_SEED: u32 = 3;
pub const RECV_STATUS_REGISTER_SEED: u32 = 7;
pub const CONFIG_REGISTER_SEED: u32 = 19;

pub const CONFIG_MESSAGE_EXISTS: u32 = 1;
pub const CONFIG_MESSAGE_HAS_ZLIB: u32 = 2;

pub const MESSAGE_HEADER_LENGTH: usize = 8;
pub const MAX_MESSAGE_DATA_LENGTH: usize = MAX_PACKET_LENGTH - MESSAGE_HEADER_LENGTH;
pub const MAX_MESSAGE_LENGTH: usize = 0xFFFF;
pub const MAX_MESSAGE_TIMEOUT: Duration = Duration::from_secs(3);

pub const MESSAGE_HOST_STDOUT: u16 = 0x7FFE;
pub const MESSAGE_HOST_STDERR: u16 = 0x7FFF;

/// Marks a message whose data is compressed.
const COMPRESSED: u16 = 0x8000;
/// The original waits forever for a program that answers but never gets anywhere. This gives up.
const STUCK_AFTER: Duration = Duration::from_secs(60);
/// The original also takes the same packets over and over, forever. The longest message has 88, so this lets a
/// program repeat all of one.
const MAX_USELESS_PACKETS: u32 = 100;
/// The original keeps unfinished messages without limit.
const MAX_PENDING: usize = 64 << 20;
/// What it takes to remember a message or a part of one, besides its data. Rather too much than too little.
const BOOKKEEPING: usize = 128;

fn sum(data: u32, seed: u32) -> u32 {
    let sum = (data & 0xFF) + ((data >> 8) & 0xFF) + ((data >> 16) & 0xFF);
    !sum.wrapping_add(seed) & 0xFF
}

pub fn checksum_valid(data: u32, seed: u32) -> bool {
    data >> 24 == sum(data, seed)
}

pub fn checksum_stamp(data: u32, seed: u32) -> u32 {
    sum(data, seed) << 24 | data & 0x00FF_FFFF
}

/// Raises [`Error::Stuck`] when nothing has moved for too long.
struct Patience(Duration);

impl Patience {
    fn new<N: Network>(dimm: &NetDimm<N>) -> Self {
        Patience(dimm.now())
    }

    fn check<N: Network>(&self, dimm: &NetDimm<N>) -> Result<()> {
        if dimm.now().saturating_sub(self.0) > STUCK_AFTER { Err(Error::Stuck) } else { Ok(()) }
    }
}

pub fn read_scratch1_register<N: Network>(dimm: &mut NetDimm<N>) -> Result<u32> {
    dimm.peek(SCRATCH1_REGISTER, PeekPoke::Long)
}

pub fn read_scratch2_register<N: Network>(dimm: &mut NetDimm<N>) -> Result<u32> {
    dimm.peek(SCRATCH2_REGISTER, PeekPoke::Long)
}

pub fn write_scratch1_register<N: Network>(dimm: &mut NetDimm<N>, value: u32) -> Result<()> {
    dimm.poke(SCRATCH1_REGISTER, PeekPoke::Long, value)
}

pub fn write_scratch2_register<N: Network>(dimm: &mut NetDimm<N>, value: u32) -> Result<()> {
    dimm.poke(SCRATCH2_REGISTER, PeekPoke::Long, value)
}

/// Read a register until its checksum is right. `None` when that takes too long.
fn read_register<N: Network>(dimm: &mut NetDimm<N>, register: u32, seed: u32) -> Result<Option<u32>> {
    dimm.connection(|dimm| {
        let start = dimm.now();
        let patience = Patience::new(dimm);
        loop {
            let mut value = 0;
            // As in the original, the time limit counts for all ones but not for zero.
            while value == 0 || (value == u32::MAX && dimm.now().saturating_sub(start) <= MAX_READ_TIMEOUT) {
                patience.check(dimm)?;
                value = dimm.peek(register, PeekPoke::Long)?;
            }
            if checksum_valid(value, seed) {
                return Ok(Some(value));
            }
            if dimm.now().saturating_sub(start) > MAX_READ_TIMEOUT {
                return Ok(None);
            }
        }
    })
}

pub fn read_send_status_register<N: Network>(dimm: &mut NetDimm<N>) -> Result<Option<u32>> {
    read_register(dimm, SEND_STATUS_REGISTER, SEND_STATUS_REGISTER_SEED)
}

pub fn write_send_status_register<N: Network>(dimm: &mut NetDimm<N>, value: u32) -> Result<()> {
    dimm.poke(SEND_STATUS_REGISTER, PeekPoke::Long, checksum_stamp(value, SEND_STATUS_REGISTER_SEED))
}

pub fn read_recv_status_register<N: Network>(dimm: &mut NetDimm<N>) -> Result<Option<u32>> {
    read_register(dimm, RECV_STATUS_REGISTER, RECV_STATUS_REGISTER_SEED)
}

pub fn write_recv_status_register<N: Network>(dimm: &mut NetDimm<N>, value: u32) -> Result<()> {
    dimm.poke(RECV_STATUS_REGISTER, PeekPoke::Long, checksum_stamp(value, RECV_STATUS_REGISTER_SEED))
}

pub fn read_config_register<N: Network>(dimm: &mut NetDimm<N>) -> Result<Option<u32>> {
    read_register(dimm, CONFIG_REGISTER, CONFIG_REGISTER_SEED)
}

/// Take the next packet from the program, if it has one.
pub fn receive_packet<N: Network>(dimm: &mut NetDimm<N>) -> Result<Option<Vec<u8>>> {
    dimm.connection(|dimm| {
        let Some(status) = read_send_status_register(dimm)? else { return Ok(None) };
        let length = ((status >> 12) & 0xFFF) as usize;
        if length == 0 {
            return Ok(None);
        }
        // Someone took part of this packet already. Start it over.
        if status & 0xFFF > 0 {
            write_send_status_register(dimm, 0)?;
        }

        let mut data: Vec<Option<u8>> = vec![None; length];
        let mut empty_reads = 0;
        let mut patience = Patience::new(dimm);
        while let Some(missing) = data.iter().position(Option::is_none) {
            patience.check(dimm)?;
            let chunk = dimm.peek(DATA_REGISTER, PeekPoke::Long)?;
            // The top byte says which three bytes these are, counting from 1.
            let position = (chunk >> 24) as usize;
            if position == 0 || position == 0xFF {
                empty_reads += 1;
                if empty_reads > MAX_EMPTY_READS {
                    write_send_status_register(dimm, missing as u32 & 0xFFF)?;
                    empty_reads = 0;
                }
                continue;
            }
            for (offset, byte) in chunk.to_be_bytes()[1..].iter().enumerate() {
                if let Some(slot) = data.get_mut((position - 1) * 3 + offset) {
                    if slot.is_none() {
                        patience = Patience::new(dimm);
                    }
                    *slot = Some(*byte);
                }
            }
        }
        write_send_status_register(dimm, length as u32 & 0xFFF)?;
        Ok(Some(data.into_iter().flatten().collect()))
    })
}

/// Give the program a packet. `false` when it did not answer in time.
pub fn send_packet<N: Network>(dimm: &mut NetDimm<N>, data: &[u8]) -> Result<bool> {
    let length = data.len();
    if length > MAX_PACKET_LENGTH {
        return Err(Error::PacketTooLong);
    }
    dimm.connection(|dimm| {
        let start = dimm.now();
        let mut sent_length = false;
        loop {
            if dimm.now().saturating_sub(start) > MAX_READ_TIMEOUT {
                return Ok(false);
            }
            let Some(status) = read_recv_status_register(dimm)? else { return Ok(false) };
            let current = ((status >> 12) & 0xFFF) as usize;
            if current == 0 {
                // The program is ready for a new packet.
                write_recv_status_register(dimm, (length as u32) << 12 & 0xFF_F000)?;
                sent_length = true;
            } else if !sent_length || current != length {
                // Cancel an old transfer.
                write_recv_status_register(dimm, 0)?;
                sent_length = false;
            } else {
                break;
            }
        }

        let mut location = 0;
        let mut furthest = 0;
        let mut patience = Patience::new(dimm);
        loop {
            patience.check(dimm)?;
            while location < length {
                let mut chunk = [((location / 3 + 1) & 0xFF) as u8, 0, 0, 0];
                let bytes = &data[location..length.min(location + 3)];
                chunk[1..=bytes.len()].copy_from_slice(bytes);
                location += bytes.len();
                dimm.poke(DATA_REGISTER, PeekPoke::Long, u32::from_be_bytes(chunk))?;
            }
            let Some(status) = read_recv_status_register(dimm)? else { return Ok(false) };
            let current = ((status >> 12) & 0xFFF) as usize;
            // The program can ask to go back to something it missed.
            location = (status & 0xFFF) as usize;
            // Only getting further counts. One that keeps changing its mind gets nowhere.
            if location > furthest {
                furthest = location;
                patience = Patience::new(dimm);
            }
            if current == 0 && location == 0 {
                return Ok(true);
            }
            if current != length {
                return Err(Error::Logic);
            }
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: u16,
    pub data: Vec<u8>,
}

/// Gets one line of status text.
pub type Print = Box<dyn FnMut(&str) + Send>;

struct Pending {
    id: u16,
    total: u16,
    /// By their place in the message.
    chunks: BTreeMap<u16, Vec<u8>>,
    last_heard: Duration,
}

impl Pending {
    fn finished(&self) -> bool {
        (0..self.total).step_by(MAX_MESSAGE_DATA_LENGTH).all(|location| self.chunks.contains_key(&location))
    }
}

/// Sends and receives whole messages. Keeps the counters and half-received messages that the original keeps in
/// global variables, so use one for as long as you talk to one program.
pub struct Messenger {
    send_sequence: u16,
    /// Below zero: take whatever comes first.
    receive_sequence: i64,
    pending: HashMap<u16, Pending>,
    /// Bytes that `pending` takes.
    held: usize,
    verbose: Option<Print>,
}

impl Default for Messenger {
    fn default() -> Self {
        Messenger { send_sequence: 1, receive_sequence: -1, pending: HashMap::new(), held: 0, verbose: None }
    }
}

impl Messenger {
    /// Continue counting from an earlier conversation.
    pub fn resume(send_sequence: u16) -> Self {
        Messenger { send_sequence, ..Default::default() }
    }

    /// Pass every line the original prints in verbose mode to `print`.
    pub fn verbose(mut self, print: Print) -> Self {
        self.verbose = Some(print);
        self
    }

    fn print(&mut self, text: impl FnOnce() -> String) {
        if let Some(print) = &mut self.verbose {
            print(&text());
        }
    }

    pub fn send<N: Network>(&mut self, dimm: &mut NetDimm<N>, message: &Message) -> Result<()> {
        if self.send_sequence == 0 {
            self.send_sequence = 1;
        }
        let config = read_config_register(dimm)?.ok_or(Error::NoConfig)?;
        if config & CONFIG_MESSAGE_EXISTS == 0 {
            return Err(Error::NoMessageProtocol);
        }
        self.print(|| format!("Sending type: {:#x}, length: {}", message.id, message.data.len()));

        let mut id = message.id & !COMPRESSED;
        let mut packed = Vec::new();
        let mut data = &message.data;
        if !data.is_empty() && config & CONFIG_MESSAGE_HAS_ZLIB != 0 {
            let compressed = compress(data)?;
            if compressed.len() + 4 < data.len() {
                packed.extend((data.len() as u32).to_le_bytes());
                packed.extend(compressed);
                self.print(|| format!("Compressed {} down to {}", message.data.len(), packed.len()));
                data = &packed;
                id |= COMPRESSED;
            }
        }

        let start = dimm.now();
        let chunks: Vec<&[u8]> =
            if data.is_empty() { vec![&[]] } else { data.chunks(MAX_MESSAGE_DATA_LENGTH).collect() };
        for (index, chunk) in chunks.into_iter().enumerate() {
            // The length and place wrap at 16 bits, as in the original. MAX_MESSAGE_LENGTH is for the caller to keep.
            let header = [id, self.send_sequence, data.len() as u16, (index * MAX_MESSAGE_DATA_LENGTH) as u16];
            let mut packet: Vec<u8> = header.into_iter().flat_map(u16::to_le_bytes).collect();
            packet.extend(chunk);
            if !send_packet(dimm, &packet)? {
                self.send_sequence = self.send_sequence.wrapping_add(1);
                let took = dimm.now().saturating_sub(start).as_secs_f64();
                self.print(|| format!("Packet transfer failed in {took:?} seconds"));
                return Err(Error::CannotSendMessage);
            }
        }
        let took = dimm.now().saturating_sub(start).as_secs_f64();
        self.print(|| format!("Packet transfer took {took:?} seconds"));
        self.send_sequence = self.send_sequence.wrapping_add(1);
        Ok(())
    }

    fn finished(&self, sequence: i64) -> bool {
        u16::try_from(sequence).ok().and_then(|sequence| self.pending.get(&sequence)).is_some_and(Pending::finished)
    }

    /// The next message, if a whole one is there.
    pub fn receive<N: Network>(&mut self, dimm: &mut NetDimm<N>) -> Result<Option<Message>> {
        let Some(config) = read_config_register(dimm)? else { return Ok(None) };
        if config & CONFIG_MESSAGE_EXISTS == 0 {
            return Err(Error::NoMessageProtocol);
        }

        let mut useless = 0;
        let finished = loop {
            if self.finished(self.receive_sequence) {
                break self.receive_sequence;
            }
            if self.receive_sequence > 1 && self.finished(1) {
                // The counter wrapped around, or the program restarted.
                self.receive_sequence = 1;
                break 1;
            }
            let current = u16::try_from(self.receive_sequence).ok().and_then(|sequence| self.pending.get(&sequence));
            if current.is_some_and(|p| dimm.now().saturating_sub(p.last_heard) > MAX_MESSAGE_TIMEOUT) {
                self.receive_sequence = -1;
            }

            let Some(packet) = receive_packet(dimm)? else {
                if self.receive_sequence < 0 && self.resynchronize() {
                    continue;
                }
                return Ok(None);
            };
            useless = if self.keep(&packet, dimm.now())? { 0 } else { useless + 1 };
            if useless > MAX_USELESS_PACKETS {
                return Err(Error::Stuck);
            }
        };

        // `finished` only says yes to a number that is in `pending`.
        let Some(pending) = u16::try_from(finished).ok().and_then(|sequence| self.forget(sequence)) else {
            return Err(Error::Logic);
        };
        // Not wrapped on purpose. The loop above handles a counter that wraps and one that restarts the same way.
        self.receive_sequence += 1;

        let mut id = pending.id;
        // Chunks at places that no message has are dropped here.
        let mut data: Vec<u8> = (0..pending.total)
            .step_by(MAX_MESSAGE_DATA_LENGTH)
            .filter_map(|location| pending.chunks.get(&location))
            .flatten()
            .copied()
            .collect();
        if config & CONFIG_MESSAGE_HAS_ZLIB != 0 && id & COMPRESSED != 0 {
            let Some((length, packed)) = data.split_first_chunk() else { return Err(Error::Decompress) };
            let length = u32::from_le_bytes(*length) as usize;
            let unpacked = decompress(packed)?;
            if unpacked.len() != length {
                return Err(Error::Decompress);
            }
            data = unpacked;
            id &= !COMPRESSED;
        }
        self.print(|| format!("Received type: {id:#x}, length: {}", data.len()));
        Ok(Some(Message { id, data }))
    }

    /// Pick the message to start from after connecting. True when one is complete.
    fn resynchronize(&mut self) -> bool {
        let Some(&first) = self.pending.keys().min() else { return false };
        let next = first.checked_add(1).unwrap_or(1);
        if self.finished(first.into()) {
            self.receive_sequence = first.into();
            true
        } else if self.finished(next.into()) {
            // The first was cut off, and the protocol has no way to ask for the rest.
            self.forget(first);
            self.receive_sequence = next.into();
            true
        } else {
            false
        }
    }

    fn forget(&mut self, sequence: u16) -> Option<Pending> {
        let pending = self.pending.remove(&sequence)?;
        self.held -= BOOKKEEPING + pending.chunks.values().map(|data| BOOKKEEPING + data.len()).sum::<usize>();
        Some(pending)
    }

    /// Store a packet. True when it held something new.
    fn keep(&mut self, packet: &[u8], now: Duration) -> Result<bool> {
        let Some((header, data)) = packet.split_first_chunk::<MESSAGE_HEADER_LENGTH>() else {
            return Err(Error::DudPacket);
        };
        let field = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
        let (id, sequence, total, location) = (field(0), field(2), field(4), field(6));

        if self.held > MAX_PENDING {
            return Err(Error::TooMuchData);
        }
        let mut new = false;
        let pending = self.pending.entry(sequence).or_insert_with(|| {
            new = true;
            self.held += BOOKKEEPING;
            Pending { id, total, chunks: BTreeMap::new(), last_heard: now }
        });
        pending.chunks.entry(location).or_insert_with(|| {
            new = true;
            self.held += BOOKKEEPING + data.len();
            data.to_vec()
        });
        if new {
            pending.last_heard = now;
        }
        Ok(new)
    }
}

fn compress(data: &[u8]) -> Result<Vec<u8>> {
    let mut zlib = Compress::new(Compression::best(), true);
    // Room for the worst case: zlib's own bound for data that does not shrink.
    let mut packed = Vec::with_capacity(data.len() + data.len() / 1000 + 64);
    match zlib.compress_vec(data, &mut packed, FlushCompress::Finish) {
        Ok(Status::StreamEnd) => Ok(packed),
        _ => Err(Error::Zlib),
    }
}

/// Like Python's `zlib.decompress`: anything after the end is ignored, and a missing end is an error.
fn decompress(packed: &[u8]) -> Result<Vec<u8>> {
    let mut zlib = Decompress::new(true);
    let mut data = Vec::with_capacity(packed.len() * 4 + 64);
    loop {
        let (read, written) = (zlib.total_in() as usize, zlib.total_out());
        match zlib.decompress_vec(&packed[read..], &mut data, FlushDecompress::None) {
            Ok(Status::StreamEnd) => return Ok(data),
            Ok(_) if data.len() == data.capacity() => data.reserve(data.len().max(64)),
            Ok(_) if zlib.total_in() as usize > read || zlib.total_out() > written => {}
            _ => return Err(Error::Zlib),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(sequence: u16, location: u16, data: &[u8]) -> Vec<u8> {
        let header = [1, sequence, 900, location];
        header.into_iter().flat_map(u16::to_le_bytes).chain(data.iter().copied()).collect()
    }

    /// Endless parts of messages that are never finished, with and without data.
    #[test]
    fn unfinished_messages_have_a_limit() {
        for size in [0, MAX_MESSAGE_DATA_LENGTH] {
            let (mut messenger, data) = (Messenger::default(), vec![7; size]);
            let most = MAX_PENDING / (size + BOOKKEEPING) + 1;
            let refused = (0..=most as u32).find(|n| {
                let packet = part(2 + (n >> 16) as u16, *n as u16, &data);
                matches!(messenger.keep(&packet, Duration::ZERO), Err(Error::TooMuchData))
            });
            assert!(refused.is_some_and(|n| n as usize > most / 2), "{size}: {refused:?}");
        }
    }

    #[test]
    fn a_message_that_is_done_with_takes_no_room() {
        let mut messenger = Messenger::default();
        for (sequence, location) in [(1, 0), (1, 300), (2, 0), (1, 0)] {
            messenger.keep(&part(sequence, location, b"abc"), Duration::ZERO).unwrap();
        }
        assert_eq!(messenger.held, 5 * BOOKKEEPING + 9);
        messenger.forget(1);
        messenger.forget(2);
        assert_eq!((messenger.held, messenger.pending.len()), (0, 0));
    }
}
