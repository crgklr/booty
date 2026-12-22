//! What the parity judge cannot cover: streaming, stopping, endless answers, and the pretend cabinet itself.

use booty_netdimm::{
    pretend::{Behavior, Cabinet},
    *,
};
use std::{
    cell::Cell,
    io::{self, Read, Write},
    ops::ControlFlow,
    rc::Rc,
    time::Duration,
};

fn dimm(cabinet: &Cabinet) -> NetDimm {
    let settings = Settings { timeout: Some(5), ..Default::default() };
    NetDimm::on(Tcp::new(cabinet.address().port()), "127.0.0.1", settings)
}

fn game(size: usize) -> Vec<u8> {
    (0..size).map(|n| (n * 31 % 253) as u8).collect()
}

fn go_on(_: u64, _: u64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

#[test]
fn a_game_arrives_whole_and_can_be_read_back() {
    let cabinet = Cabinet::start("127.0.0.1:0", Behavior { keep_data: true, ..Default::default() }).unwrap();
    let (mut dimm, data) = (dimm(&cabinet), game(100_000));
    let sent = dimm.send(&mut data.as_slice(), data.len() as u64, SendOptions::default(), &mut go_on).unwrap();
    assert_eq!(sent, crc(&mut data.as_slice()).unwrap());
    dimm.reboot().unwrap();
    let info = dimm.info().unwrap();
    assert_eq!((info.current_game_crc, info.game_crc_status), (sent, CrcStatus::Valid));
    let mut back = Vec::new();
    assert_eq!(dimm.receive(&mut back, &mut |_, _| {}).unwrap(), Some(100_000));
    assert_eq!(back, data);
    assert!(cabinet.game().unwrap().running);
}

#[test]
fn canceling_stops_between_pieces_and_leaves_no_game() {
    let cabinet = Cabinet::start("127.0.0.1:0", Behavior::default()).unwrap();
    let data = game(500_000);
    let mut stop = |done, _| if done >= 65536 { ControlFlow::Break(()) } else { ControlFlow::Continue(()) };
    let result = dimm(&cabinet).send(&mut data.as_slice(), data.len() as u64, SendOptions::default(), &mut stop);
    assert!(matches!(result, Err(Error::Canceled)), "{result:?}");
    // The next answer comes after everything before it has been handled.
    assert_eq!(dimm(&cabinet).info().unwrap().game_crc_status, CrcStatus::Invalid);
    assert_eq!((cabinet.received(), cabinet.game()), (65536, None));
}

#[test]
fn a_source_that_ends_early_is_an_error_and_no_valid_game() {
    let cabinet = Cabinet::start("127.0.0.1:0", Behavior::default()).unwrap();
    let result = dimm(&cabinet).send(&mut game(40_000).as_slice(), 90_000, SendOptions::default(), &mut go_on);
    assert!(matches!(result, Err(Error::Source(_))), "{result:?}");
    assert_eq!(dimm(&cabinet).info().unwrap().game_crc_status, CrcStatus::Invalid);
}

#[test]
fn a_real_timeout_ends_the_wait() {
    let cabinet = Cabinet::start("127.0.0.1:0", Behavior { silent: true, ..Default::default() }).unwrap();
    let settings = Settings { timeout: Some(1), ..Default::default() };
    let mut dimm = NetDimm::on(Tcp::new(cabinet.address().port()), "127.0.0.1", settings);
    let start = std::time::Instant::now();
    assert!(matches!(dimm.identify(), Err(Error::Receive(_))));
    assert!((900..3000).contains(&start.elapsed().as_millis()));
}

#[test]
fn power_off_refuses_and_power_on_comes_back() {
    let cabinet = Cabinet::start("127.0.0.1:0", Behavior::default()).unwrap();
    assert_eq!(dimm(&cabinet).identify().unwrap().firmware_version, Version::V3_17);
    cabinet.power(false);
    std::thread::sleep(Duration::from_millis(50));
    assert!(matches!(dimm(&cabinet).identify(), Err(Error::Connect(_) | Error::Send(_) | Error::Receive(_))));
    cabinet.power(true);
    std::thread::sleep(Duration::from_millis(50));
    assert!(dimm(&cabinet).identify().is_ok());
}

/// Answers a download with data that never ends.
struct Endless(Rc<Cell<usize>>);

impl Network for Endless {
    type Stream = EndlessStream;
    fn connect(&self, _: &str, _: Option<Duration>) -> io::Result<EndlessStream> {
        Ok(EndlessStream(self.0.clone(), 0))
    }
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

struct EndlessStream(Rc<Cell<usize>>, usize);

impl Stream for EndlessStream {
    fn set_timeout(&mut self, _: Duration) -> io::Result<()> {
        Ok(())
    }
}

impl Read for EndlessStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Packets of 65000 bytes, none marked as the last.
        let header = [0xE8, 0xFD, 0x80, 0x04];
        for byte in buffer.iter_mut() {
            *byte = header.get(self.1 % 65004).copied().unwrap_or(0);
            self.1 += 1;
        }
        self.0.set(self.1);
        Ok(buffer.len())
    }
}

impl Write for EndlessStream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_endless_answer_is_cut_off() {
    let taken = Rc::new(Cell::new(0));
    let mut dimm = NetDimm::on(Endless(taken.clone()), "10.0.0.9", Settings::default());
    assert!(matches!(dimm.receive_chunk(0, 100), Err(Error::TooMuchData)));
    assert!(taken.get() < 20 << 20);
}

/// A real connection with a small send buffer. Counts how often the system took only part of what it was given.
struct SmallBuffer {
    tcp: Tcp,
    partial: Rc<Cell<usize>>,
}

struct SmallBufferLink(TcpLink, Rc<Cell<usize>>);

impl Network for SmallBuffer {
    type Stream = SmallBufferLink;
    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<SmallBufferLink> {
        let link = self.tcp.connect(ip, timeout)?;
        socket2::SockRef::from(&link).set_send_buffer_size(8192)?;
        Ok(SmallBufferLink(link, self.partial.clone()))
    }
    fn now(&self) -> Duration {
        self.tcp.now()
    }
}

impl Stream for SmallBufferLink {
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.0.set_timeout(timeout)
    }
}

impl Read for SmallBufferLink {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for SmallBufferLink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let taken = self.0.write(data)?;
        self.1.set(self.1.get() + usize::from(taken < data.len()));
        Ok(taken)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// The original loses bytes here (deviations.md, 1).
#[test]
fn a_slow_receiver_and_a_small_buffer_lose_nothing() {
    let behavior = Behavior { keep_data: true, slow_start: Duration::from_millis(1500), ..Default::default() };
    let cabinet = Cabinet::start("127.0.0.1:0", behavior).unwrap();
    let partial = Rc::new(Cell::new(0));
    // It stops listening for longer than this timeout, in the middle of a packet.
    let network = SmallBuffer { tcp: Tcp::new(cabinet.address().port()), partial: partial.clone() };
    let settings = Settings { timeout: Some(1), ..Default::default() };
    let mut sender = NetDimm::on(network, "127.0.0.1", settings);
    let data = game(2_000_000);
    // Without the first exchange, which would wait for an answer.
    let options = SendOptions { disable_now_loading: true, ..Default::default() };
    sender.send(&mut data.as_slice(), data.len() as u64, options, &mut go_on).unwrap();
    assert!(partial.get() > 0, "nothing was ever taken in part, so this proves nothing");
    cabinet.change(|behavior| behavior.slow_start = Duration::ZERO);
    let (mut dimm, mut back) = (dimm(&cabinet), Vec::new());
    dimm.reboot().unwrap();
    dimm.receive(&mut back, &mut |_, _| {}).unwrap();
    let wrong = back.iter().zip(&data).position(|(a, b)| a != b);
    assert_eq!((back.len(), wrong), (data.len(), None));
}

/// When the receiver stops altogether, a packet that went out in part is an error, never a success.
#[test]
fn a_receiver_that_stops_is_an_error() {
    let deaf = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let network = SmallBuffer { tcp: Tcp::new(deaf.local_addr().unwrap().port()), partial: Rc::default() };
    let settings = Settings { timeout: Some(1), ..Default::default() };
    let mut sender = NetDimm::on(network, "127.0.0.1", settings);
    let options = SendOptions { disable_now_loading: true, ..Default::default() };
    let data = game(20_000_000);
    let result = sender.send(&mut data.as_slice(), data.len() as u64, options, &mut go_on);
    assert!(matches!(result, Err(Error::Send(_))), "{result:?}");
}

/// The original keeps a connection it has given up on, and uses it when it opens after all (deviations.md, 7;
/// `parity/exam/late_connect.py` on branch `exam` shows that). This closes it.
#[test]
fn a_connection_that_comes_late_is_not_used() {
    // With its waiting line full, Linux ignores the first knock. The next comes a second later, too late.
    let cabinet = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    cabinet.bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into()).unwrap();
    cabinet.listen(0).unwrap();
    let cabinet: std::net::TcpListener = cabinet.into();
    let _filler = std::net::TcpStream::connect(cabinet.local_addr().unwrap()).unwrap();

    let network = Tcp::new(cabinet.local_addr().unwrap().port());
    let mut dimm = NetDimm::on(network, "127.0.0.1", Settings::default());
    let first = dimm.reboot();
    assert!(matches!(&first, Err(Error::Connect(cause)) if cause.kind() == io::ErrorKind::TimedOut), "{first:?}");
    cabinet.accept().unwrap();
    // Time enough for the knocks after 1 and 3 seconds.
    std::thread::sleep(Duration::from_secs(3));
    let second = dimm.reboot();
    assert!(matches!(&second, Err(Error::Send(cause)) if cause.kind() == io::ErrorKind::BrokenPipe), "{second:?}");
    cabinet.set_nonblocking(true).unwrap();
    if let Ok((mut late, _)) = cabinet.accept() {
        late.set_nonblocking(false).unwrap();
        assert_eq!(late.read(&mut [0; 100]).unwrap_or(0), 0, "something was sent on the late connection");
    }
}
