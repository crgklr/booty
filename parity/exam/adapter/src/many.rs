//! `--many`: programs that never stop, which no script can hold. Each line says how the port ended, after how many
//! packets, how much time of the pretend clock, and the most memory this process ever had. Nothing is compared:
//! the original does not end.
use crate::port::{self, Network, Stream, *};
use std::{cell::RefCell, collections::VecDeque, io, rc::Rc, time::Duration};

/// A NAOMI program: packet n comes from `make`. `back` answers a packet being sent with these places in turn.
struct Program {
    make: Box<dyn Fn(u32) -> Vec<u8>>,
    packet: Vec<u8>,
    made: u32,
    at: usize,
    back: Vec<u32>,
    sending: Option<u32>,
    turn: usize,
    pokes: u32,
    now: Duration,
    tick: Duration,
    incoming: Vec<u8>,
    outgoing: VecDeque<u8>,
}

#[derive(Clone)]
struct Net(Rc<RefCell<Program>>);

fn stamp(value: u32, seed: u32) -> u32 {
    let sum = (value & 255) + (value >> 8 & 255) + (value >> 16 & 255) + seed;
    (!sum & 255) << 24 | value & 0xFF_FFFF
}

impl Program {
    fn peek(&mut self, register: u32) -> u32 {
        match register {
            CONFIG_REGISTER => stamp(1, 19),
            SEND_STATUS_REGISTER => {
                if self.packet.is_empty() {
                    self.packet = (self.make)(self.made);
                    self.made += 1;
                    self.at = 0;
                }
                stamp((self.packet.len() as u32) << 12 | self.at as u32, 3)
            }
            DATA_REGISTER => {
                let mut chunk = [((self.at / 3 + 1) & 0xFF) as u8, 0, 0, 0];
                let bytes = &self.packet[self.at.min(self.packet.len())..self.packet.len().min(self.at + 3)];
                chunk[1..=bytes.len()].copy_from_slice(bytes);
                self.at += 3;
                u32::from_be_bytes(chunk)
            }
            RECV_STATUS_REGISTER => match self.sending {
                None => stamp(0, 7),
                Some(length) if self.pokes == 0 => stamp(length << 12, 7),
                Some(length) => {
                    self.turn += 1;
                    stamp(length << 12 | self.back[(self.turn - 1) % self.back.len()], 7)
                }
            },
            _ => 0,
        }
    }

    fn poke(&mut self, register: u32, value: u32) {
        match register {
            SEND_STATUS_REGISTER if value >> 12 & 0xFFF == 0 && value & 0xFFF == self.packet.len() as u32 => self.packet.clear(),
            RECV_STATUS_REGISTER => self.sending = Some(value >> 12 & 0xFFF).filter(|&length| length > 0),
            DATA_REGISTER => self.pokes += 1,
            _ => {}
        }
    }
}

impl Network for Net {
    type Stream = Net;
    fn connect(&self, _: &str, _: Option<Duration>) -> io::Result<Net> {
        Ok(self.clone())
    }
    fn now(&self) -> Duration {
        self.0.borrow().now
    }
}

impl Stream for Net {
    fn set_timeout(&mut self, _: Duration) -> io::Result<()> {
        Ok(())
    }
}

impl io::Write for Net {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut p = self.0.borrow_mut();
        p.incoming.extend_from_slice(data);
        while p.incoming.len() >= 4 {
            let size = 4 + usize::from(u16::from_le_bytes([p.incoming[0], p.incoming[1]]));
            if p.incoming.len() < size {
                break;
            }
            let packet: Vec<u8> = p.incoming.drain(..size).collect();
            let word = |at: usize| u32::from_le_bytes(packet[at..at + 4].try_into().unwrap());
            match packet[3] {
                0x10 => {
                    let value = p.peek(word(4));
                    p.now = p.now + p.tick;
                    p.outgoing.extend([8, 0, 0, 0x10, 1, 0, 0, 0]);
                    p.outgoing.extend(value.to_le_bytes());
                }
                0x11 => p.poke(word(4), word(12)),
                _ => {}
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl io::Read for Net {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.borrow_mut().outgoing.read(out)
    }
}

fn frame(sequence: u32, total: u16, place: u16, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in [9, sequence as u16, total, place] {
        out.extend(field.to_le_bytes());
    }
    out.extend(data);
    out
}

fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status.lines().find(|line| line.starts_with("VmHWM")).unwrap().split_whitespace().skip(1).collect::<Vec<_>>().join(" ")
}

pub fn run() {
    let net = |make: Box<dyn Fn(u32) -> Vec<u8>>, back: Vec<u32>, tick: u64| {
        let (now, tick) = (Duration::ZERO, Duration::from_micros(tick));
        let (incoming, outgoing) = (Vec::new(), VecDeque::new());
        let program = Program { make, packet: vec![], made: 0, at: 0, back, sending: None, turn: 0, pokes: 0, now, tick, incoming, outgoing };
        Net(Rc::new(RefCell::new(program)))
    };
    let programs: Vec<(&str, Box<dyn Fn(u32) -> Vec<u8>>)> = vec![
        ("one packet again and again", Box::new(|_| frame(5, 1504, 0, b"x"))),
        ("the first part of 65,536 messages, then again", Box::new(|n| frame(n, 1504, 0, b""))),
        ("empty parts, 32,768 to a message", Box::new(|n| frame(n >> 15, 1504, (n as u16) << 1 | 1, b""))),
        ("full parts", Box::new(|n| frame(n >> 15, 1504, (n as u16) << 1 | 1, &[7; 751]))),
    ];
    for (name, make) in programs {
        let net = net(make, vec![], 0);
        let mut dimm = port::NetDimm::on(net.clone(), "10.0.0.9", port::Settings::default());
        let mut messenger = Messenger::default();
        let end = messenger.receive(&mut dimm);
        println!("{name}: {:?} after {} packets, {}", end.map(drop).unwrap_err(), net.0.borrow().made, memory());
    }
    for (name, back) in [("back and forth", vec![3, 6]), ("stays", vec![3]), ("three places in turn", vec![9, 3, 6])] {
        let net = net(Box::new(|_| vec![]), back, 10_000);
        let mut dimm = port::NetDimm::on(net.clone(), "10.0.0.9", port::Settings::default());
        let end = send_packet(&mut dimm, &[1; 10]);
        println!("send, {name}: {end:?} after {:?} and {} writes", net.now(), net.0.borrow().pokes);
    }
}
