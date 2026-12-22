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
