//! The link to the cabinet. A trait, so the parity judge can replay a recorded cabinet with its own clock.

use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs},
    os::fd::{AsFd, BorrowedFd},
    time::{Duration, Instant},
};

/// The NetDIMM always listens here.
pub const PORT: u16 = 10703;

pub trait Network {
    type Stream: Stream;
    /// `None` waits as long as the system does.
    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<Self::Stream>;
    /// Time since some fixed moment. Never goes backward.
    fn now(&self) -> Duration;
}

pub trait Stream: Read + Write {
    /// How long a read or write may wait. Zero is not at all.
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()>;
}

/// A real network connection.
#[derive(Debug, Clone)]
pub struct Tcp {
    port: u16,
    start: Instant,
}

impl Tcp {
    /// `port` is [`PORT`] for a real NetDIMM.
    pub fn new(port: u16) -> Self {
        Tcp { port, start: Instant::now() }
    }
}

impl Default for Tcp {
    fn default() -> Self {
        Tcp::new(PORT)
    }
}

impl Network for Tcp {
    type Stream = TcpLink;

    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<TcpLink> {
        let address = resolve(ip, self.port)?;
        let stream = match timeout {
            Some(timeout) => TcpStream::connect_timeout(&address, timeout)?,
            None => TcpStream::connect(address)?,
        };
        Ok(TcpLink(stream))
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

#[derive(Debug)]
pub struct TcpLink(TcpStream);

/// For socket options.
impl AsFd for TcpLink {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

fn resolve(ip: &str, port: u16) -> io::Result<SocketAddr> {
    // An address in numbers never needs a lookup, so nothing is asked of the network.
    if let Ok(ip) = ip.parse::<Ipv4Addr>() {
        return Ok((ip, port).into());
    }
    (ip, port)
        .to_socket_addrs()?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no IPv4 address"))
}

impl Stream for TcpLink {
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        if timeout.is_zero() {
            return self.0.set_nonblocking(true);
        }
        self.0.set_read_timeout(Some(timeout))?;
        self.0.set_write_timeout(Some(timeout))
    }
}

impl Read for TcpLink {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for TcpLink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
