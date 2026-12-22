//! The Rust half of `parity/netdimm`: goes through cases that the judge has already run on the original.
//!
//! `replay FILE`: each line of FILE holds a case and everything a cabinet did in it. Prints each outcome as a line.
//! `serve FILE`: a pretend cabinet for each line of FILE. Prints their ports, and once its input closes, every byte
//! that each one received.
//! `tcp FILE`: the operations over real connections to those, with time running `hurry` times as fast.

use booty_netdimm::*;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    error::Error as _,
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    ops::ControlFlow,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

// ---- A cabinet that plays back what happened to the original ----

#[derive(Default)]
struct Record {
    connect: Value,
    timeouts: Vec<f64>,
    sent: Vec<u8>,
    order: Vec<(&'static str, usize)>,
    closed: bool,
    events: VecDeque<(f64, String)>,
    send_limit: Option<usize>,
    /// Takes only half of what is sent at once, as a busy network may.
    half_sends: bool,
}

impl Record {
    fn note(&mut self, what: &'static str, amount: usize) {
        match self.order.last_mut() {
            Some((last, total)) if *last == what => *total += amount,
            _ => self.order.push((what, amount)),
        }
    }
}

impl Record {
    fn describe(&self) -> Value {
        json!({
            "connect": self.connect,
            "timeouts": self.timeouts,
            "sent": hex(&self.sent),
            "order": self.order,
            "closed": self.closed,
            "left": self.events.len(),
        })
    }
}

#[derive(Clone, Default)]
struct Playback {
    now: Rc<Cell<f64>>,
    script: Rc<Vec<Value>>,
    records: Rc<RefCell<Vec<Rc<RefCell<Record>>>>>,
}

struct Played {
    now: Rc<Cell<f64>>,
    record: Rc<RefCell<Record>>,
}

fn seconds(timeout: Duration) -> f64 {
    timeout.as_secs_f64()
}

impl Network for Playback {
    type Stream = Played;

    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<Played> {
        let number = self.records.borrow().len();
        let Some(script) = self.script.get(number) else {
            return Err(io::Error::other("the original never made this connection"));
        };
        let result = script["result"].as_str().unwrap();
        let events = script["events"].as_array().unwrap().iter();
        let record = Rc::new(RefCell::new(Record {
            connect: json!([ip, PORT, timeout.map(seconds), result]),
            events: events.map(|e| (e[0].as_f64().unwrap(), e[1].as_str().unwrap().to_owned())).collect(),
            send_limit: script["send_limit"].as_u64().map(|limit| limit as usize),
            half_sends: flag(script, "half_sends"),
            ..Record::default()
        }));
        self.records.borrow_mut().push(record.clone());
        match result {
            "refused" => return Err(io::ErrorKind::ConnectionRefused.into()),
            "timeout" => {
                self.now.set(self.now.get() + timeout.map_or(130.0, seconds));
                return Err(io::ErrorKind::TimedOut.into());
            }
            _ => {}
        }
        Ok(Played { now: self.now.clone(), record })
    }

    fn now(&self) -> Duration {
        Duration::from_secs_f64(self.now.get())
    }
}

impl Stream for Played {
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.record.borrow_mut().timeouts.push(seconds(timeout));
        Ok(())
    }
}

impl Read for Played {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut record = self.record.borrow_mut();
        let Some((delay, what)) = record.events.pop_front() else {
            return Err(io::Error::other("the original never read this far"));
        };
        self.now.set(self.now.get() + delay);
        match what.as_str() {
            "timeout" => return Err(io::ErrorKind::TimedOut.into()),
            "reset" => return Err(io::ErrorKind::ConnectionReset.into()),
            "eof" => return Ok(0),
            _ => {}
        }
        let data = unhex(&what);
        let amount = data.len().min(buffer.len());
        buffer[..amount].copy_from_slice(&data[..amount]);
        if amount < data.len() {
            record.events.push_front((0.0, hex(&data[amount..])));
        }
        record.note("receive", amount);
        Ok(amount)
    }
}

impl Write for Played {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut record = self.record.borrow_mut();
        if record.send_limit.is_some_and(|limit| record.sent.len() >= limit) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        let data = if record.half_sends && data.len() > 1000 { &data[..data.len() / 2] } else { data };
        record.sent.extend(data);
        record.note("send", data.len());
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Played {
    fn drop(&mut self) {
        self.record.borrow_mut().closed = true;
    }
}

// ---- Real connections, with every wait shortened by the same factor ----

struct Hurried {
    tcp: Tcp,
    hurry: u32,
    small_buffer: Option<usize>,
}

struct HurriedLink(TcpLink, u32);

impl Network for Hurried {
    type Stream = HurriedLink;

    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<HurriedLink> {
        let link = self.tcp.connect(ip, timeout.map(|timeout| timeout / self.hurry))?;
        if let Some(size) = self.small_buffer {
            socket2::SockRef::from(&link).set_send_buffer_size(size)?;
        }
        Ok(HurriedLink(link, self.hurry))
    }

    fn now(&self) -> Duration {
        self.tcp.now() * self.hurry
    }
}

impl Stream for HurriedLink {
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.0.set_timeout(timeout / self.1)
    }
}

impl Read for HurriedLink {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for HurriedLink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

// ---- The operations ----

fn hex(data: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    data.iter().flat_map(|b| [DIGITS[usize::from(b >> 4)] as char, DIGITS[usize::from(b & 15)] as char]).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16).expect("hex") as u8;
    text.as_bytes().chunks(2).map(|pair| digit(pair[0]) << 4 | digit(pair[1])).collect()
}

/// What the original raises for the same problem.
fn error_of(error: &Error) -> Value {
    let kind = match error {
        Error::Connect(_)
        | Error::NotConnected
        | Error::Send(_)
        | Error::Receive(_)
        | Error::UnexpectedReply(_)
        | Error::UnexpectedLength(_)
        | Error::UnexpectedCrcStatus(_)
        | Error::Misaligned(_)
        | Error::KeyLength => "NetDimmException",
        Error::NoConfig
        | Error::NoMessageProtocol
        | Error::CannotSendMessage
        | Error::DudPacket
        | Error::Decompress => "MessageException",
        Error::PacketTooLong | Error::Logic => "Exception",
        Error::RegisterSize(_) | Error::OutOfRange => return json!({"error": "struct.error", "text": ""}),
        Error::Zlib => return json!({"error": "zlib.error", "text": ""}),
        Error::Unaligned => return json!({"error": "ValueError", "text": ""}),
        Error::Canceled => return json!({"error": "canceled", "text": ""}),
        Error::Stuck => return json!({"error": "stuck", "text": ""}),
        Error::TooMuchData => return json!({"error": "too much data", "text": ""}),
        Error::Source(_) | Error::Sink(_) => return json!({"error": "io", "text": error.to_string()}),
    };
    if let Some(cause) = error.source().filter(|cause| cause.to_string().starts_with("the original never")) {
        return json!({"error": kind, "text": cause.to_string()});
    }
    json!({"error": kind, "text": error.to_string()})
}

type Lines = Arc<Mutex<Vec<Value>>>;

#[derive(Default)]
struct Notes {
    progress: Vec<Vec<(u64, u64)>>,
    log: Lines,
}

struct Runner {
    notes: Notes,
    messenger: Messenger,
    /// The verbose flag is per call in the original.
    verbose: Arc<Mutex<bool>>,
    gave_up: bool,
}

fn number(op: &Value, name: &str) -> u32 {
    op[name].as_u64().unwrap() as u32
}

fn bytes(op: &Value, name: &str) -> Vec<u8> {
    unhex(op[name].as_str().unwrap())
}

fn flag(op: &Value, name: &str) -> bool {
    op[name].as_bool().unwrap_or(false)
}

impl Runner {
    fn run<N: Network>(&mut self, dimm: &mut NetDimm<N>, ops: &Value) -> Vec<Value> {
        let mut steps = Vec::new();
        for op in ops.as_array().unwrap() {
            let mut step = match self.perform(dimm, op) {
                Ok(value) => json!({"value": value}),
                Err(error) => error_of(&error),
            };
            // The original is still waiting at this point, so there is nothing to compare the rest with.
            self.gave_up |= step["error"] == "stuck";
            if self.gave_up {
                step = error_of(&Error::Stuck);
            }
            steps.push(step);
            if self.gave_up {
                break;
            }
        }
        steps
    }

    fn perform<N: Network>(&mut self, dimm: &mut NetDimm<N>, op: &Value) -> Result<Value> {
        let nothing = |()| Value::Null;
        let size = || match op["size"].as_u64().unwrap() {
            1 => PeekPoke::Byte,
            2 => PeekPoke::Short,
            _ => PeekPoke::Long,
        };
        Ok(match op["op"].as_str().unwrap() {
            "connection" => Value::Array(dimm.connection(|dimm| Ok(self.run(dimm, &op["ops"])))?),
            "host_mode" => json!(dimm.host_mode()?),
            "dimm_mode" => json!(dimm.dimm_mode()?),
            "set_host_mode" => nothing(dimm.set_host_mode(number(op, "mode") as u8)?),
            "set_dimm_mode" => nothing(dimm.set_dimm_mode(number(op, "mode") as u8)?),
            "close" => nothing(dimm.close()?),
            "info" => {
                let info = dimm.info()?;
                json!([
                    info.current_game_crc,
                    info.current_game_size,
                    info.game_crc_status as u8,
                    info.memory_size,
                    info.firmware_version.value(),
                    info.available_game_memory,
                    info.control_address
                ])
            }
            "send" => {
                let data = bytes(op, "data");
                let key = op.get("key").map(|_| bytes(op, "key"));
                let options = SendOptions {
                    key: key.as_deref(),
                    disable_crc_check: flag(op, "disable_crc_check"),
                    disable_now_loading: flag(op, "disable_now_loading"),
                };
                let mut calls = Vec::new();
                let result = dimm.send(&mut data.as_slice(), data.len() as u64, options, &mut |done, total| {
                    calls.push((done, total));
                    if op["cancel_at"] == json!(calls.len()) {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                });
                self.keep_progress(op, calls);
                result.map(|_| Value::Null)?
            }
            "receive" => {
                let (mut data, mut calls) = (Vec::new(), Vec::new());
                let result = dimm.receive(&mut data, &mut |done, total| calls.push((done, total)));
                self.keep_progress(op, calls);
                match result? {
                    Some(size) => {
                        assert_eq!(size, data.len() as u64);
                        json!(hex(&data))
                    }
                    None => Value::Null,
                }
            }
            "send_chunk" => nothing(dimm.send_chunk(number(op, "offset"), &bytes(op, "data"))?),
            "receive_chunk" => json!(hex(&dimm.receive_chunk(number(op, "offset"), number(op, "length"))?)),
            "set_time_limit" => nothing(dimm.set_time_limit(number(op, "minutes"))?),
            "reboot" => nothing(dimm.reboot()?),
            "wipe_current_game" => nothing(dimm.wipe_current_game()?),
            "peek" => json!(dimm.peek(number(op, "address"), size())?),
            "poke" => nothing(dimm.poke(number(op, "address"), size(), number(op, "value"))?),
            "crc" => json!(crc(&mut bytes(op, "data").as_slice()).unwrap()),
            "repr" => json!(format!("{dimm:?}")),
            "checksum" => {
                let (value, seed) = (number(op, "value"), number(op, "seed"));
                json!([checksum_valid(value, seed), checksum_stamp(value, seed)])
            }
            "register" => match op["function"].as_str().unwrap() {
                "read_scratch1_register" => json!(read_scratch1_register(dimm)?),
                "read_scratch2_register" => json!(read_scratch2_register(dimm)?),
                "read_send_status_register" => json!(read_send_status_register(dimm)?),
                "read_recv_status_register" => json!(read_recv_status_register(dimm)?),
                "read_config_register" => json!(read_config_register(dimm)?),
                "write_scratch1_register" => nothing(write_scratch1_register(dimm, number(op, "value"))?),
                "write_scratch2_register" => nothing(write_scratch2_register(dimm, number(op, "value"))?),
                "write_send_status_register" => nothing(write_send_status_register(dimm, number(op, "value"))?),
                "write_recv_status_register" => nothing(write_recv_status_register(dimm, number(op, "value"))?),
                other => panic!("{other}"),
            },
            "send_packet" => json!(send_packet(dimm, &bytes(op, "data"))?),
            "receive_packet" => json!(receive_packet(dimm)?.map(|data| hex(&data))),
            "send_message" => {
                *self.verbose.lock().unwrap() = flag(op, "verbose");
                let message = Message { id: number(op, "id") as u16, data: bytes(op, "data") };
                nothing(self.messenger.send(dimm, &message)?)
            }
            "receive_message" => {
                *self.verbose.lock().unwrap() = flag(op, "verbose");
                json!(self.messenger.receive(dimm)?.map(|message| json!([message.id, hex(&message.data)])))
            }
            "constants" => json!({
                "MAX_PACKET_LENGTH": MAX_PACKET_LENGTH,
                "MAX_READ_TIMEOUT": seconds(MAX_READ_TIMEOUT),
                "MAX_EMPTY_READS": MAX_EMPTY_READS,
                "MAX_FAILED_WRITES": MAX_FAILED_WRITES,
                "DATA_REGISTER": DATA_REGISTER,
                "SEND_STATUS_REGISTER": SEND_STATUS_REGISTER,
                "RECV_STATUS_REGISTER": RECV_STATUS_REGISTER,
                "CONFIG_REGISTER": CONFIG_REGISTER,
                "SCRATCH1_REGISTER": SCRATCH1_REGISTER,
                "SCRATCH2_REGISTER": SCRATCH2_REGISTER,
                "SEND_STATUS_REGISTER_SEED": SEND_STATUS_REGISTER_SEED,
                "RECV_STATUS_REGISTER_SEED": RECV_STATUS_REGISTER_SEED,
                "CONFIG_REGISTER_SEED": CONFIG_REGISTER_SEED,
                "CONFIG_MESSAGE_EXISTS": CONFIG_MESSAGE_EXISTS,
                "CONFIG_MESSAGE_HAS_ZLIB": CONFIG_MESSAGE_HAS_ZLIB,
                "MESSAGE_HEADER_LENGTH": MESSAGE_HEADER_LENGTH,
                "MAX_MESSAGE_DATA_LENGTH": MAX_MESSAGE_DATA_LENGTH,
                "MAX_MESSAGE_LENGTH": MAX_MESSAGE_LENGTH,
                "MAX_MESSAGE_TIMEOUT": seconds(MAX_MESSAGE_TIMEOUT),
                "MESSAGE_HOST_STDOUT": MESSAGE_HOST_STDOUT,
                "MESSAGE_HOST_STDERR": MESSAGE_HOST_STDERR,
            }),
            "enums" => {
                let statuses = [
                    CrcStatus::Checking,
                    CrcStatus::Valid,
                    CrcStatus::Invalid,
                    CrcStatus::BadMemory,
                    CrcStatus::Disabled,
                ];
                let sizes = [PeekPoke::Byte, PeekPoke::Short, PeekPoke::Long];
                let timeouts: serde_json::Map<_, _> =
                    Target::ALL.iter().map(|t| (t.value().to_owned(), json!(t.default_timeout()))).collect();
                json!([
                    Version::ALL.map(Version::value),
                    Target::ALL.map(Target::value),
                    statuses.map(|status| status as u8),
                    sizes.map(|size| size as u8),
                    timeouts
                ])
            }
            "packet" => {
                let packet = Packet::new(number(op, "kind") as u8, number(op, "flags") as u8, &bytes(op, "data"));
                json!([packet.kind, packet.flags, hex(&packet.data), packet.length()])
            }
            other => panic!("{other}"),
        })
    }

    fn keep_progress(&mut self, op: &Value, calls: Vec<(u64, u64)>) {
        if op["callback"] != json!(false) {
            self.notes.progress.push(calls);
        }
    }
}

/// `connections` looks at what the network saw while the last connection may still be open, as the original's can.
fn run_case<N: Network>(case: &Value, network: N, connections: impl FnOnce() -> Value) -> Value {
    let settings = &case["settings"];
    let settings = Settings {
        version: settings["version"].as_str().map(|value| Version::from_value(value).unwrap()),
        target: settings["target"].as_str().map(|value| Target::from_value(value).unwrap()),
        timeout: settings["timeout"].as_i64(),
    };
    let notes = Notes::default();
    let mut dimm = NetDimm::on(network, case["ip"].as_str().unwrap_or("10.0.0.9"), settings);
    if !case["log"].is_null() {
        let log = notes.log.clone();
        dimm = dimm.with_log(Box::new(move |text, newline| log.lock().unwrap().push(json!([text, newline]))));
    }
    let verbose = Arc::new(Mutex::new(false));
    let (log, on) = (notes.log.clone(), verbose.clone());
    let messenger =
        Messenger::resume(case["send_sequence"].as_u64().unwrap_or(1) as u16).verbose(Box::new(move |line| {
            if *on.lock().unwrap() {
                log.lock().unwrap().push(json!([line, true]));
            }
        }));
    let mut runner = Runner { notes, messenger, verbose, gave_up: false };
    let steps = runner.run(&mut dimm, &case["ops"]);
    let log = runner.notes.log.lock().unwrap().clone();
    let version = dimm.version.value();
    json!({
        "steps": steps,
        "progress": runner.notes.progress,
        "log": log,
        "version": version,
        "connections": connections(),
    })
}

fn replay(case: &Value) -> Value {
    let playback = Playback { script: Rc::new(case["script"].as_array().unwrap().clone()), ..Playback::default() };
    let records = playback.records.clone();
    run_case(case, playback, || records.borrow().iter().map(|record| record.borrow().describe()).collect())
}

fn tcp(case: &Value) -> Value {
    let hurry = case["hurry"].as_u64().unwrap() as u32;
    let tcp = Tcp::new(case["port"].as_u64().unwrap() as u16);
    let small_buffer = case["small_buffer"].as_u64().map(|size| size as usize);
    run_case(case, Hurried { tcp, hurry, small_buffer }, || Value::Null)
}

fn serve(cases: impl Iterator<Item = Value>) {
    let cabinets: Vec<_> = cases
        .map(|case| {
            let world = &case["world"];
            let behavior = pretend::Behavior {
                record: true,
                keep_data: true,
                silent: flag(world, "silent"),
                trickle: flag(world, "trickle"),
                slow_start: Duration::from_millis(world["slow_start"].as_u64().unwrap_or(0)),
                break_after: world["break_after"].as_u64().unwrap_or(0),
                breaks: u32::from(!world["break_after"].is_null()),
                spoil: world["spoil"].as_array().map(|spoil| {
                    let how = match spoil[1].as_str().unwrap() {
                        "kind" => pretend::Spoil::Kind,
                        "short" => pretend::Spoil::Short,
                        "long" => pretend::Spoil::Long,
                        _ => pretend::Spoil::Cut,
                    };
                    (spoil[0].as_u64().unwrap() as u32, how)
                }),
                ..pretend::Behavior::default()
            };
            let cabinet = pretend::Cabinet::start("127.0.0.1:0", behavior).unwrap();
            if let Some(size) = world["game"].as_u64() {
                cabinet.insert_game(&(0..size).map(|n| (n * 7 % 251) as u8).collect::<Vec<_>>());
            }
            (cabinet, flag(world, "off"))
        })
        .collect();
    // Only now, or another cabinet could be given the port that this one no longer listens on.
    cabinets.iter().filter(|(_, off)| *off).for_each(|(cabinet, _)| cabinet.power(false));
    std::thread::sleep(Duration::from_millis(50));
    let cabinets: Vec<_> = cabinets.into_iter().map(|(cabinet, _)| cabinet).collect();
    println!("{}", json!(cabinets.iter().map(|cabinet| cabinet.address().port()).collect::<Vec<_>>()));
    io::stdin().read_to_end(&mut Vec::new()).unwrap();
    for cabinet in cabinets {
        println!("{}", json!(cabinet.recording().iter().map(|bytes| hex(bytes)).collect::<Vec<_>>()));
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let lines = BufReader::new(File::open(&arguments[2]).unwrap()).lines();
    let cases = lines.map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
    match arguments[1].as_str() {
        "replay" => cases.for_each(|case| println!("{}", replay(&case))),
        "serve" => serve(cases),
        "tcp" => {
            let running: Vec<_> = cases.map(|case| std::thread::spawn(move || tcp(&case))).collect();
            running.into_iter().for_each(|case| println!("{}", case.join().unwrap()));
        }
        other => panic!("{other}"),
    }
}
