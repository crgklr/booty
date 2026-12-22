//! Looking for cabinets, on the cabinet network and nowhere else.

use crate::link::Patient;
use booty_netdimm::{NetDimm, Settings};
use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream},
    str::FromStr,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

const WORKERS: usize = 32;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// Seconds to wait for a NetDIMM's name once connected.
const ANSWER_TIMEOUT: i64 = 2;
/// For the whole of it, however slowly it comes.
const ANSWER_LIMIT: Duration = Duration::from_secs(4);

/// The network the cabinet is on. Never larger than 1,024 addresses, and never on the open internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CabinetNetwork {
    first: Ipv4Addr,
    bits: u32,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0:?} is not a private network such as 10.77.0.0/24, from /22 to /32")]
pub struct BadNetwork(String);

/// Private, local, or this computer: addresses that never lead to the internet.
pub fn is_local(address: Ipv4Addr) -> bool {
    address.is_private() || address.is_loopback() || address.is_link_local()
}

impl FromStr for CabinetNetwork {
    type Err = BadNetwork;

    fn from_str(text: &str) -> Result<Self, BadNetwork> {
        let parse = || {
            let (address, bits) = text.split_once('/')?;
            let (address, bits) = (address.parse::<Ipv4Addr>().ok()?, bits.parse::<u32>().ok()?);
            if !(22..=32).contains(&bits) || !is_local(address) {
                return None;
            }
            let first = Ipv4Addr::from(u32::from(address) & (u32::MAX << (32 - bits)));
            Some(CabinetNetwork { first, bits })
        };
        parse().ok_or_else(|| BadNetwork(text.to_owned()))
    }
}

impl fmt::Display for CabinetNetwork {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.first, self.bits)
    }
}

impl CabinetNetwork {
    /// Every address a device can have.
    fn addresses(self) -> impl Iterator<Item = Ipv4Addr> {
        let (first, size) = (u32::from(self.first), 1u32 << (32 - self.bits));
        // The first and last address of a network are not devices, except in the very smallest ones.
        let edge = u32::from(size > 2);
        (first + edge..=first + (size - 1) - edge).map(Ipv4Addr::from)
    }
}

/// The addresses where a NetDIMM answers. `known` is not touched and is part of the answer: it is where a game may
/// be running.
pub fn find(network: CabinetNetwork, port: u16, known: Option<Ipv4Addr>) -> Vec<String> {
    let addresses: Vec<Ipv4Addr> = network.addresses().filter(|address| Some(*address) != known).collect();
    let next = AtomicU32::new(0);
    let found = Mutex::new(Vec::from_iter(known));
    thread::scope(|scope| {
        for _ in 0..WORKERS.min(addresses.len()) {
            scope.spawn(|| {
                while let Some(&address) = addresses.get(next.fetch_add(1, Ordering::Relaxed) as usize) {
                    if is_cabinet(address, port) {
                        found.lock().unwrap_or_else(PoisonError::into_inner).push(address);
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    found.sort();
    found.iter().map(Ipv4Addr::to_string).collect()
}

fn is_cabinet(address: Ipv4Addr, port: u16) -> bool {
    // Most addresses are empty, and this gives up on them sooner than a NetDIMM connection would.
    if TcpStream::connect_timeout(&SocketAddr::new(IpAddr::V4(address), port), CONNECT_TIMEOUT).is_err() {
        return false;
    }
    let settings = Settings { timeout: Some(ANSWER_TIMEOUT), ..Settings::default() };
    NetDimm::on(Patient::new(port, Some(ANSWER_LIMIT), None), &address.to_string(), settings).identify().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_netdimm::pretend::{Behavior, Cabinet};

    fn list(text: &str) -> Vec<String> {
        text.parse::<CabinetNetwork>().unwrap().addresses().map(|address| address.to_string()).collect()
    }

    #[test]
    fn only_devices_of_a_small_private_network() {
        assert_eq!(list("10.77.0.5/30"), ["10.77.0.5", "10.77.0.6"]);
        assert_eq!(list("127.0.0.1/32"), ["127.0.0.1"]);
        assert_eq!(list("192.168.1.0/24").len(), 254);
        for bad in ["8.8.8.0/24", "10.0.0.0/8", "10.0.0.0/21", "10.0.0.0/33", "10.0.0.0", "x/24", "", "172.32.0.0/24"] {
            assert!(bad.parse::<CabinetNetwork>().is_err(), "{bad}");
        }
        // The top of the address space must not overflow.
        assert_eq!(list("192.168.255.255/32"), ["192.168.255.255"]);
    }

    #[test]
    fn finds_a_cabinet_and_nothing_else() {
        let network = "127.0.0.1/32".parse().unwrap();
        let cabinet = Cabinet::start("127.0.0.1:0", Behavior::default()).unwrap();
        assert_eq!(find(network, cabinet.address().port(), None), ["127.0.0.1"]);
        // It asked who is there, and nothing more.
        assert!(cabinet.seen().iter().all(|seen| [0x01, 0x18].contains(&seen.kind)));

        let quiet = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(find(network, quiet.local_addr().unwrap().port(), None).is_empty());

        let seen = cabinet.seen().len();
        assert_eq!(find(network, cabinet.address().port(), Some(Ipv4Addr::LOCALHOST)), ["127.0.0.1"]);
        assert_eq!(cabinet.seen().len(), seen);
    }
}
