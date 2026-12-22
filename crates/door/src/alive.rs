//! Tells systemd that the door is alive, so that a frozen one is started again.
//!
//! The word goes out from the drawing thread, and only for a frame that was really drawn. A still screen draws nothing
//! by itself, so [`Alive::beat`] asks for one frame each time; if that never comes, neither does the word.

use std::{
    env, io,
    os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr, UnixDatagram},
        },
    },
    time::Duration,
};

pub struct Alive {
    to: UnixDatagram,
    /// How often to say so.
    pub every: Duration,
    /// A frame was asked for and has not been drawn.
    waiting: bool,
}

impl Alive {
    /// `None` when systemd does not check on the door.
    pub fn from_environment() -> Option<Self> {
        let limit = env::var("WATCHDOG_USEC").ok()?.parse().ok().filter(|&limit| limit > 0)?;
        // The variables may have been meant for the program that started this one.
        if env::var("WATCHDOG_PID").is_ok_and(|pid| pid != std::process::id().to_string()) {
            return None;
        }
        let name = env::var_os("NOTIFY_SOCKET")?;
        let to = connect(name.as_bytes()).inspect_err(|e| log::error!("cannot reach systemd: {e}")).ok()?;
        Some(Self::new(to, Duration::from_micros(limit)))
    }

    fn new(to: UnixDatagram, limit: Duration) -> Self {
        // Three chances within the limit. The first word goes out with the first frame.
        Self { to, every: limit / 3, waiting: true }
    }

    /// Time for another word. True if a frame must be drawn for it.
    pub fn beat(&mut self) -> bool {
        !std::mem::replace(&mut self.waiting, true)
    }

    /// A frame was drawn.
    pub fn drawn(&mut self) {
        if std::mem::take(&mut self.waiting)
            && let Err(e) = self.to.send(b"WATCHDOG=1")
        {
            log::warn!("systemd did not take the word: {e}");
        }
    }
}

fn connect(name: &[u8]) -> io::Result<UnixDatagram> {
    let address = match name {
        [b'@', name @ ..] => SocketAddr::from_abstract_name(name)?,
        name => SocketAddr::from_pathname(std::ffi::OsStr::from_bytes(name))?,
    };
    let socket = UnixDatagram::unbound()?;
    socket.connect_addr(&address)?;
    // The drawing thread waits for nobody.
    socket.set_nonblocking(true)?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(from: &UnixDatagram) -> usize {
        let mut text = [0; 32];
        let mut count = 0;
        while let Ok(length) = from.recv(&mut text) {
            assert_eq!(&text[..length], b"WATCHDOG=1");
            count += 1;
        }
        count
    }

    #[test]
    fn only_a_drawn_frame_says_that_the_door_is_alive() {
        let name = format!("booty-door-test-{}", std::process::id());
        let systemd = UnixDatagram::bind_addr(&SocketAddr::from_abstract_name(&name).unwrap()).unwrap();
        systemd.set_nonblocking(true).unwrap();
        let mut alive = Alive::new(connect(format!("@{name}").as_bytes()).unwrap(), Duration::from_secs(9));
        assert_eq!(alive.every, Duration::from_secs(3));
        alive.drawn();
        assert_eq!(words(&systemd), 1);
        // Many frames between two beats are one word.
        assert!(alive.beat());
        alive.drawn();
        alive.drawn();
        assert_eq!(words(&systemd), 1);
        // Drawing has stopped, though the thread still runs: silence, however many beats go by.
        assert!(alive.beat());
        assert!(!alive.beat());
        assert!(!alive.beat());
        assert_eq!(words(&systemd), 0);
    }
}
