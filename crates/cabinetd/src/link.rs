//! The service's own patience with the cabinet. The port waits as the original does: each piece of an answer may
//! take its time, and there is no end to the pieces. Here a whole question has a limit, and a cancel ends any wait.

use booty_netdimm::{Network, Stream, Tcp, TcpLink};
use std::{
    io::{self, ErrorKind, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// How soon a wait notices that it is over.
const GLANCE: Duration = Duration::from_millis(100);

#[derive(Clone)]
struct Limits {
    end: Option<Instant>,
    canceled: Option<Arc<AtomicBool>>,
}

impl Limits {
    fn check(&self) -> io::Result<()> {
        if self.canceled.as_ref().is_some_and(|canceled| canceled.load(Ordering::Relaxed)) {
            return Err(io::Error::new(ErrorKind::ConnectionAborted, "canceled"));
        }
        if self.end.is_some_and(|end| Instant::now() >= end) {
            return Err(io::Error::new(ErrorKind::TimedOut, "the whole answer took too long"));
        }
        Ok(())
    }
}

pub struct Patient {
    tcp: Tcp,
    limits: Limits,
}

impl Patient {
    /// Everything together may take `limit`. `None` is for sending a game, which takes as long as it moves.
    pub fn new(port: u16, limit: Option<Duration>, canceled: Option<&Arc<AtomicBool>>) -> Self {
        let end = limit.map(|limit| Instant::now() + limit);
        Patient { tcp: Tcp::new(port), limits: Limits { end, canceled: canceled.cloned() } }
    }
}

impl Network for Patient {
    type Stream = PatientLink;

    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<PatientLink> {
        self.limits.check()?;
        let mut link = self.tcp.connect(ip, timeout)?;
        link.set_timeout(GLANCE)?;
        Ok(PatientLink { link, limits: self.limits.clone(), timeout: GLANCE })
    }

    fn now(&self) -> Duration {
        self.tcp.now()
    }
}

pub struct PatientLink {
    link: TcpLink,
    limits: Limits,
    /// How long the port wants to wait for one piece.
    timeout: Duration,
}

impl PatientLink {
    fn wait<T>(&mut self, mut attempt: impl FnMut(&mut TcpLink) -> io::Result<T>) -> io::Result<T> {
        let start = Instant::now();
        loop {
            self.limits.check()?;
            match attempt(&mut self.link) {
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                        && start.elapsed() < self.timeout => {}
                result => return result,
            }
        }
    }
}

impl Stream for PatientLink {
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.timeout = timeout;
        Ok(())
    }
}

impl Read for PatientLink {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.wait(|link| link.read(buffer))
    }
}

impl Write for PatientLink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.wait(|link| link.write(data))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.link.flush()
    }
}
