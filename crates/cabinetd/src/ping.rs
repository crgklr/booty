//! One ping: the only thing Booty sends to a cabinet while a game runs.

use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io::{self, Read},
    net::{Ipv4Addr, SocketAddrV4},
    sync::atomic::{AtomicU16, Ordering},
    time::{Duration, Instant},
};

pub trait Ping: Send + Sync {
    /// Whether `address` answers.
    fn ping(&self, address: Ipv4Addr) -> io::Result<bool>;
}

const TIMEOUT: Duration = Duration::from_secs(1);
const ECHO_REQUEST: u8 = 8;
const ECHO_REPLY: u8 = 0;

/// A real ping. Works without rights where `net.ipv4.ping_group_range` allows it, and otherwise needs `CAP_NET_RAW`.
#[derive(Debug, Default)]
pub struct Icmp {
    sequence: AtomicU16,
}

fn socket() -> io::Result<Socket> {
    let open = |kind| Socket::new(Domain::IPV4, kind, Some(Protocol::ICMPV4));
    open(Type::DGRAM).or_else(|_| open(Type::RAW))
}

fn checksum(data: &[u8]) -> u16 {
    let pairs = data.chunks(2).map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0)));
    let mut sum: u32 = pairs.sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// The packet without its IP header, which only one of the two kinds of socket includes.
fn without_ip_header(packet: &[u8]) -> &[u8] {
    match packet.first() {
        Some(first) if first >> 4 == 4 => packet.get(usize::from(first & 0xF) * 4..).unwrap_or_default(),
        _ => packet,
    }
}

impl Icmp {
    /// Fails when this program may not ping at all.
    pub fn new() -> io::Result<Self> {
        socket()?;
        Ok(Icmp::default())
    }
}

impl Ping for Icmp {
    fn ping(&self, address: Ipv4Addr) -> io::Result<bool> {
        let mut socket = socket()?;
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        let mut request = [ECHO_REQUEST, 0, 0, 0, 0xB0, 0x07, sequence[0], sequence[1], b'b', b'o', b'o', b't', b'y'];
        let sum = checksum(&request).to_be_bytes();
        request[2..4].copy_from_slice(&sum);
        // Connected, so the system passes on answers from this address only.
        socket.connect(&SocketAddrV4::new(address, 0).into())?;
        let start = Instant::now();
        if socket.send(&request).is_err() {
            // No route, or the network is down: nobody there.
            return Ok(false);
        }
        let mut answer = [0; 128];
        loop {
            let left = TIMEOUT.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(false);
            }
            socket.set_read_timeout(Some(left))?;
            let Ok(length) = socket.read(&mut answer) else { return Ok(false) };
            let answer = without_ip_header(&answer[..length]);
            if answer.first() == Some(&ECHO_REPLY) && answer.get(6..) == Some(&request[6..]) {
                return Ok(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_answers() {
        assert!(Icmp::new().unwrap().ping(Ipv4Addr::LOCALHOST).unwrap());
    }

    #[test]
    fn checksums_and_headers() {
        // The example from RFC 1071.
        assert_eq!(checksum(&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]), !0xddf2);
        assert_eq!(without_ip_header(&[0x45; 21]), &[0x45]);
        assert_eq!(without_ip_header(&[0x4F, 1]), &[] as &[u8]);
        assert_eq!(without_ip_header(&[0, 1]), &[0, 1]);
    }
}
