//! Answers the exam's netdimm questions with the Rust port.
//!
//!     exam-adapter questions.jsonl > port.jsonl                 the pretend cabinet and clock of peer.py
//!     exam-adapter questions.jsonl --tcp SECONDS > port.jsonl   real connections on 127.0.0.1; longer cases are left out
//!
//! It only translates. What cannot be asked of the port is answered {"unsupported": why}, never guessed.

mod many;
mod peer;

use booty_netdimm as port;
use peer::{Net, World};
use port::{Error, Message, Messenger, NetDimm, PeekPoke, SendOptions, Settings, Target, Version};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    env,
    error::Error as _,
    io::{self, BufRead, Write},
    ops::ControlFlow,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

type Dimm = NetDimm<Net>;

/// What the current step caused besides its result. Global, because the port's callbacks must be `Send`.
static LOG: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static PROGRESS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static PRINTED: Mutex<String> = Mutex::new(String::new());
static VERBOSE: AtomicBool = AtomicBool::new(false);

enum Answer {
    Ok(Value),
    Err(Error),
    Skipped,
    Unsupported(&'static str),
}

/// `u32::try_from(v)`, or leave the step: the port's types cannot say this number.
macro_rules! fit {
    ($t:ty, $v:expr) => {
        match <$t>::try_from($v.as_i64().expect("a number")) {
            Ok(v) => v,
            Err(_) => return Answer::Unsupported(concat!("does not fit ", stringify!($t))),
        }
    };
}

fn hex(data: &[u8]) -> Value {
    let mut text = String::with_capacity(data.len() * 2);
    for b in data {
        text.push(char::from_digit(u32::from(b >> 4), 16).unwrap());
        text.push(char::from_digit(u32::from(b & 15), 16).unwrap());
    }
    json!({ "b": text })
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

pub fn blob(value: &Value) -> Vec<u8> {
    let spec = &value["b"];
    if let Some(text) = spec.as_str() {
        return unhex(text);
    }
    let mut data = Vec::new();
    for part in spec.as_array().expect("bytes") {
        let n = part["n"].as_u64().unwrap_or(0) as usize;
        if let Some(text) = part["hex"].as_str() {
            data.extend(unhex(text));
        } else if let Some(fill) = part["fill"].as_u64() {
            data.resize(data.len() + n, fill as u8);
        } else {
            let mut x = (part["rand"].as_i64().expect("rand") as u32).max(1);
            for _ in 0..n {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                data.push(x as u8);
            }
        }
    }
    data
}

/// The Python error that stands for one of the system's.
fn system(error: &io::Error, reading: bool) -> Value {
    use io::ErrorKind::*;
    // An error with neither a number nor words was made by the port itself, not by the connection.
    let own = error.raw_os_error().is_none() && error.get_ref().is_none();
    let name = match error.kind() {
        // The port's own 10 seconds. The original raises this same error inside, then wraps it.
        TimedOut if own && reading => {
            return json!({"type": "NetDimmException", "msg": "Could not receive data from NetDimm"});
        }
        TimedOut | WouldBlock => "TimeoutError",
        ConnectionRefused => "ConnectionRefusedError",
        ConnectionReset => "ConnectionResetError",
        BrokenPipe => "BrokenPipeError",
        InvalidInput => "ValueError",
        NotConnected => "OSError",
        UnexpectedEof => "end of data",
        _ => "other",
    };
    json!({"type": name, "msg": error.to_string()})
}

fn error(error: &Error) -> Value {
    let name = match error {
        Error::Connect(_) | Error::NotConnected | Error::Send(_) | Error::Receive(_) => "NetDimmException",
        Error::UnexpectedReply(_) | Error::UnexpectedLength(_) | Error::UnexpectedCrcStatus(_) => "NetDimmException",
        Error::KeyLength | Error::Misaligned(_) => "NetDimmException",
        Error::RegisterSize(_) | Error::OutOfRange => "struct.error",
        Error::Unaligned => "ValueError",
        Error::PacketTooLong | Error::Logic => "Exception",
        Error::NoConfig | Error::NoMessageProtocol | Error::CannotSendMessage => "MessageException",
        Error::DudPacket | Error::Decompress => "MessageException",
        Error::Zlib => "zlib.error",
        // The exam's own callback stopped the send; in Python it does that by raising RuntimeError.
        Error::Canceled => "RuntimeError",
        Error::Source(_) | Error::Sink(_) | Error::Stuck | Error::TooMuchData => "only in the port",
    };
    let mut value = json!({"type": name, "msg": error.to_string()});
    if let Some(cause) = error.source().and_then(|e| e.downcast_ref::<io::Error>()) {
        value["cause"] = system(cause, matches!(error, Error::Receive(_)));
    }
    value
}

fn version(v: Version) -> String {
    format!("VERSION_{}", v.value().replace('.', "_"))
}

fn target(t: Target) -> String {
    format!("TARGET_{}", t.value().to_uppercase())
}

fn status(s: port::CrcStatus) -> &'static str {
    match s {
        port::CrcStatus::Checking => "STATUS_CHECKING",
        port::CrcStatus::Valid => "STATUS_VALID",
        port::CrcStatus::Invalid => "STATUS_INVALID",
        port::CrcStatus::BadMemory => "STATUS_BAD_MEMORY",
        port::CrcStatus::Disabled => "STATUS_DISABLED",
    }
}

fn size(step: &Value) -> PeekPoke {
    match step["type"].as_str().unwrap() {
        "TYPE_BYTE" => PeekPoke::Byte,
        "TYPE_SHORT" => PeekPoke::Short,
        _ => PeekPoke::Long,
    }
}

fn answer<T>(result: port::Result<T>, write: impl FnOnce(T) -> Value) -> Answer {
    match result {
        Ok(value) => Answer::Ok(write(value)),
        Err(error) => Answer::Err(error),
    }
}

fn nothing(result: port::Result<()>) -> Answer {
    answer(result, |()| Value::Null)
}

fn note(done: u64, total: u64) -> usize {
    let mut all = PROGRESS.lock().unwrap();
    all.push(json!([done, total]));
    all.len()
}

struct Case {
    net: Net,
    data: HashMap<String, Vec<u8>>,
    messenger: Messenger,
    results: Vec<Value>,
}

impl Case {
    fn bytes(&self, value: &Value) -> Vec<u8> {
        match value["h"].as_str() {
            Some(name) => self.data[name].clone(),
            None => blob(value),
        }
    }

    /// Something this step needs was never made.
    fn missing(&self, step: &Value, dimm: bool) -> bool {
        let known = |v: &Value| v.as_str().is_none_or(|n| self.data.contains_key(n) || (n == "n" && dimm));
        !known(&step["h"]) || step.as_object().unwrap().values().any(|v| v.is_object() && !known(&v["h"]))
    }

    fn push(&mut self, answer: Answer) {
        let mut r = Map::new();
        match answer {
            Answer::Ok(value) => r.insert("ok".into(), value),
            Answer::Err(e) => r.insert("err".into(), error(&e)),
            Answer::Skipped => r.insert("skipped".into(), true.into()),
            Answer::Unsupported(why) => r.insert("unsupported".into(), why.into()),
        };
        let printed = std::mem::take(&mut *PRINTED.lock().unwrap());
        if !printed.is_empty() {
            r.insert("out".into(), printed.into());
        }
        for (name, list) in [("log", &LOG), ("progress", &PROGRESS)] {
            let list = std::mem::take(&mut *list.lock().unwrap());
            if !list.is_empty() {
                r.insert(name.into(), list.into());
            }
        }
        self.results.push(Value::Object(r));
    }

    fn make(&self, step: &Value) -> Option<Dimm> {
        for (k, v) in step["env"].as_object().into_iter().flatten() {
            // Safe here: nothing else reads or writes the environment at this moment.
            unsafe { env::set_var(k, v.as_str().unwrap()) };
        }
        let settings = Settings {
            version: step["version"].as_str().and_then(|n| Version::ALL.into_iter().find(|&v| version(v) == n)),
            target: step["target"].as_str().and_then(|n| Target::ALL.into_iter().find(|&t| target(t) == n)),
            timeout: step["timeout"].as_i64(),
        };
        let dimm = NetDimm::on(self.net.clone(), "127.0.0.1", settings);
        match step["log"].as_str() {
            None => Some(dimm),
            Some("fail") => None,
            Some(_) => Some(dimm.with_log(Box::new(|text, newline| LOG.lock().unwrap().push(json!([text, newline]))))),
        }
    }

    /// Do the steps from `at` on. Returns after `nd.close`, with the number of the next step.
    fn run(&mut self, steps: &[Value], mut at: usize, dimm: &mut Option<Dimm>) -> usize {
        while at < steps.len() {
            let step = &steps[at];
            at += 1;
            if self.missing(step, dimm.is_some()) {
                self.push(Answer::Skipped);
                continue;
            }
            match step["op"].as_str().unwrap() {
                "nd.new" => {
                    *dimm = self.make(step);
                    self.push(match dimm {
                        Some(_) => Answer::Ok(Value::Null),
                        None => Answer::Unsupported("a log callback cannot fail"),
                    });
                }
                "nd.open" => {
                    let mut next = None;
                    let mut held = dimm.take().unwrap();
                    let result = held.connection(|open| {
                        self.push(Answer::Ok(Value::Null));
                        next = Some(self.inside(steps, at, open));
                        Ok(())
                    });
                    *dimm = Some(held);
                    match (result, next) {
                        (Ok(()), Some(next)) => at = next,
                        (Err(e), None) => self.push(Answer::Err(e)),
                        _ => unreachable!(),
                    }
                }
                _ => {
                    let result = self.call(step, dimm.as_mut());
                    self.push(result);
                }
            }
        }
        at
    }

    fn inside(&mut self, steps: &[Value], mut at: usize, dimm: &mut Dimm) -> usize {
        while at < steps.len() {
            let step = &steps[at];
            at += 1;
            if step["op"] == "nd.close" {
                self.push(Answer::Ok(Value::Null));
                break;
            }
            let result = if self.missing(step, true) { Answer::Skipped } else { self.call(step, Some(dimm)) };
            self.push(result);
        }
        at
    }

    fn call(&mut self, step: &Value, dimm: Option<&mut Dimm>) -> Answer {
        let op = step["op"].as_str().unwrap();
        let named = || step["h"].as_str().unwrap().to_owned();
        // Calls that need no cabinet.
        match op {
            "fb.new" => {
                self.data.insert(step["as"].as_str().unwrap().into(), self.bytes(&step["data"]));
                return Answer::Ok(Value::Null);
            }
            "fb.set" => {
                let at = step["i"].as_u64().unwrap() as usize;
                self.data.get_mut(&named()).unwrap()[at] = step["value"].as_u64().unwrap() as u8;
                return Answer::Ok(Value::Null);
            }
            "fb.append" => {
                let more = self.bytes(&step["data"]);
                self.data.get_mut(&named()).unwrap().extend(more);
                return Answer::Ok(Value::Null);
            }
            "nd.crc" => {
                let crc = port::crc(&mut self.bytes(&step["data"]).as_slice()).expect("memory does not fail");
                return Answer::Ok(crc.into());
            }
            "constants" => return Answer::Ok(constants()),
            "pk.checksum_valid" => {
                return Answer::Ok(port::checksum_valid(fit!(u32, step["data"]), fit!(u32, step["seed"])).into());
            }
            "pk.checksum_stamp" => {
                return Answer::Ok(port::checksum_stamp(fit!(u32, step["data"]), fit!(u32, step["seed"])).into());
            }
            "pk.set_state" => {
                self.messenger.exam_set(fit!(u16, step["send_sequence"]), step["recv_sequence"].as_i64().unwrap());
                return Answer::Ok(Value::Null);
            }
            "pk.state" => {
                let (send, receive, pending) = self.messenger.exam_state();
                let pending: Vec<Value> = pending
                    .into_iter()
                    .map(|(q, id, total, parts)| {
                        let parts: Vec<Value> = parts.iter().map(|(at, d)| json!([at, hex(d)])).collect();
                        json!([q, id, total, parts])
                    })
                    .collect();
                return Answer::Ok(json!([["send_sequence", send], ["recv_sequence", receive], ["pending", pending]]));
            }
            _ => {}
        }

        let dimm = dimm.expect("a NetDimm");
        let wants_progress = !matches!(step["progress"], Value::Null | Value::Bool(false));
        match op {
            "nd.state" => Answer::Ok(json!([["ip", dimm.ip], ["version", version(dimm.version)], ["target", target(dimm.target)], ["timeout", dimm.timeout]])),
            "nd.repr" => Answer::Ok(format!("{dimm:?}").into()),
            "nd.info" => answer(dimm.info(), |i| {
                json!({"current_game_crc": i.current_game_crc, "current_game_size": i.current_game_size,
                    "game_crc_status": status(i.game_crc_status), "memory_size": i.memory_size,
                    "firmware_version": version(i.firmware_version), "available_game_memory": i.available_game_memory,
                    "control_address": i.control_address})
            }),
            "nd.send" => {
                let data = self.bytes(&step["data"]);
                let key = step["key"].is_object().then(|| blob(&step["key"]));
                let options = SendOptions {
                    key: key.as_deref(),
                    disable_crc_check: step["disable_crc_check"] == true,
                    disable_now_loading: step["disable_now_loading"] == true,
                };
                let stop = step["progress"].as_u64();
                let mut progress = |done, total| {
                    if wants_progress && Some(note(done, total) as u64) == stop {
                        return ControlFlow::Break(());
                    }
                    ControlFlow::Continue(())
                };
                answer(dimm.send(&mut data.as_slice(), data.len() as u64, options, &mut progress), |_| Value::Null)
            }
            "nd.receive" => {
                let mut data = Vec::new();
                let mut progress = |done, total| {
                    if wants_progress {
                        note(done, total);
                    }
                };
                answer(dimm.receive(&mut data, &mut progress), |size| match size {
                    None => Value::Null,
                    Some(size) if size == data.len() as u64 => hex(&data),
                    Some(size) => json!({"wrong size returned": size}),
                })
            }
            "nd.send_chunk" => nothing(dimm.send_chunk(fit!(u32, step["offset"]), &self.bytes(&step["data"]))),
            "nd.receive_chunk" => {
                answer(dimm.receive_chunk(fit!(u32, step["offset"]), fit!(u32, step["length"])), |d| hex(&d))
            }
            "nd.reboot" => nothing(dimm.reboot()),
            "nd.set_time_limit" => nothing(dimm.set_time_limit(fit!(u32, step["limit"]))),
            "nd.wipe_current_game" => nothing(dimm.wipe_current_game()),
            "nd.peek" => answer(dimm.peek(fit!(u32, step["addr"]), size(step)), Value::from),
            "nd.poke" => nothing(dimm.poke(fit!(u32, step["addr"]), size(step), fit!(u32, step["data"]))),
            "nd.private" => {
                let args: Vec<i64> = step["args"].as_array().into_iter().flatten().map(|v| v.as_i64().unwrap()).collect();
                let mut fits = true;
                let result = dimm.connection(|dimm| {
                    dimm.exam_private(step["name"].as_str().unwrap(), &args).unwrap_or_else(|| {
                        fits = false;
                        Ok(None)
                    })
                });
                if fits { answer(result, |v| v.map_or(Value::Null, Value::from)) } else { Answer::Unsupported("does not fit the private call") }
            }
            "pk.read_scratch1_register" => answer(port::read_scratch1_register(dimm), Value::from),
            "pk.read_scratch2_register" => answer(port::read_scratch2_register(dimm), Value::from),
            "pk.read_send_status_register" => answer(port::read_send_status_register(dimm), Value::from),
            "pk.read_recv_status_register" => answer(port::read_recv_status_register(dimm), Value::from),
            "pk.read_config_register" => answer(port::read_config_register(dimm), Value::from),
            "pk.write_scratch1_register" => nothing(port::write_scratch1_register(dimm, fit!(u32, step["value"]))),
            "pk.write_scratch2_register" => nothing(port::write_scratch2_register(dimm, fit!(u32, step["value"]))),
            "pk.write_send_status_register" => nothing(port::write_send_status_register(dimm, fit!(u32, step["value"]))),
            "pk.write_recv_status_register" => nothing(port::write_recv_status_register(dimm, fit!(u32, step["value"]))),
            "pk.receive_packet" => answer(port::receive_packet(dimm), |p| p.map_or(Value::Null, |d| hex(&d))),
            "pk.send_packet" => answer(port::send_packet(dimm, &blob(&step["data"])), Value::from),
            "pk.send_message" => {
                VERBOSE.store(step["verbose"] == true, Ordering::Relaxed);
                let message = Message { id: fit!(u16, step["id"]), data: blob(&step["data"]) };
                nothing(self.messenger.send(dimm, &message))
            }
            "pk.receive_message" => {
                VERBOSE.store(step["verbose"] == true, Ordering::Relaxed);
                answer(self.messenger.receive(dimm), |m| m.map_or(Value::Null, |m| json!({"id": m.id, "data": hex(&m.data)})))
            }
            _ => Answer::Unsupported("no such operation here"),
        }
    }
}

/// A line the port prints, with times written as the exam writes them.
fn print(text: &str) {
    if !VERBOSE.load(Ordering::Relaxed) {
        return;
    }
    let mut words: Vec<&str> = text.split(' ').collect();
    for i in 2..words.len() {
        if words[i] == "seconds" && matches!(words[i - 2], "in" | "took") {
            words[i - 1] = "<time>";
        }
    }
    let mut all = PRINTED.lock().unwrap();
    all.push_str(&words.join(" "));
    all.push('\n');
}

fn constants() -> Value {
    let time = |d: std::time::Duration| json!({"float": format!("{:?}", d.as_secs_f64())});
    json!([
        ["CONFIG_MESSAGE_EXISTS", port::CONFIG_MESSAGE_EXISTS],
        ["CONFIG_MESSAGE_HAS_ZLIB", port::CONFIG_MESSAGE_HAS_ZLIB],
        ["CONFIG_REGISTER", port::CONFIG_REGISTER],
        ["CONFIG_REGISTER_SEED", port::CONFIG_REGISTER_SEED],
        ["DATA_REGISTER", port::DATA_REGISTER],
        ["MAX_EMPTY_READS", port::MAX_EMPTY_READS],
        ["MAX_FAILED_WRITES", port::MAX_FAILED_WRITES],
        ["MAX_MESSAGE_DATA_LENGTH", port::MAX_MESSAGE_DATA_LENGTH],
        ["MAX_MESSAGE_LENGTH", port::MAX_MESSAGE_LENGTH],
        ["MAX_MESSAGE_TIMEOUT", time(port::MAX_MESSAGE_TIMEOUT)],
        ["MAX_PACKET_LENGTH", port::MAX_PACKET_LENGTH],
        ["MAX_READ_TIMEOUT", time(port::MAX_READ_TIMEOUT)],
        ["MESSAGE_HEADER_LENGTH", port::MESSAGE_HEADER_LENGTH],
        ["MESSAGE_HOST_STDERR", port::MESSAGE_HOST_STDERR],
        ["MESSAGE_HOST_STDOUT", port::MESSAGE_HOST_STDOUT],
        ["RECV_STATUS_REGISTER", port::RECV_STATUS_REGISTER],
        ["RECV_STATUS_REGISTER_SEED", port::RECV_STATUS_REGISTER_SEED],
        ["SCRATCH1_REGISTER", port::SCRATCH1_REGISTER],
        ["SCRATCH2_REGISTER", port::SCRATCH2_REGISTER],
        ["SEND_STATUS_REGISTER", port::SEND_STATUS_REGISTER],
        ["SEND_STATUS_REGISTER_SEED", port::SEND_STATUS_REGISTER_SEED],
    ])
}

fn split(raw: &[u8]) -> Vec<Value> {
    let (mut packets, mut at) = (Vec::new(), 0);
    while at < raw.len() {
        let left = raw.len() - at;
        let size = if left >= 4 { 4 + usize::from(u16::from_le_bytes([raw[at], raw[at + 1]])) } else { left };
        packets.push(hex(&raw[at..at + size.min(left)]));
        at += size;
    }
    packets
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args[1] == "--many" {
        return many::run();
    }
    let longest: Option<f64> = args.iter().position(|a| a == "--tcp").map(|i| args[i + 1].parse().expect("seconds"));
    let file = io::BufReader::new(std::fs::File::open(&args[1]).expect("the questions"));
    let mut out = io::BufWriter::new(io::stdout().lock());
    std::panic::set_hook(Box::new(|_| {}));
    for line in file.lines() {
        let question: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = question["id"].as_str().unwrap();
        if !id.starts_with("netdimm.") {
            continue;
        }
        if let Some(longest) = longest
            && (question["model_only"] == true || question["seconds"].as_f64().unwrap() > longest || question["net"] == json!([]))
        {
            continue;
        }
        for name in ["NETDIMM_TIMEOUT_SECONDS", "ALTERNATE_TIMEOUT_HANDLING", "DEFAULT_TIMEOUT_HANDLING"] {
            // Safe here: the threads of the case before have ended.
            unsafe { env::remove_var(name) };
        }
        let world = World::new(question["net"].as_array().unwrap().clone(), longest.is_some());
        let messenger = Messenger::default().verbose(Box::new(print));
        let mut case = Case { net: world.clone(), data: HashMap::new(), messenger, results: Vec::new() };
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let mut dimm = None;
            case.run(question["steps"].as_array().unwrap(), 0, &mut dimm);
        }));
        if let Err(panic) = ran {
            let text = panic.downcast_ref::<String>().cloned().or(panic.downcast_ref::<&str>().map(|s| s.to_string()));
            let text = text.unwrap_or_default();
            case.results.push(if text == "hang" { json!({"hang": true}) } else { json!({"panic": text}) });
            for list in [&LOG, &PROGRESS] {
                list.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
        }
        let wire: Vec<Value> = world.finish().iter().map(|raw| Value::from(split(raw))).collect();
        writeln!(out, "{}", json!({"id": id, "results": case.results, "wire": wire})).unwrap();
    }
}
