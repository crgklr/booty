//! The cabinet service with a pretend cabinet behind it, for working on the door without hardware.
//!
//!     cargo run -p booty-cabinetd --example pretend_cabinet -- [options]
//!
//! Give the door the same `BOOTY_SOCKET`. While it runs, type `help` for ways to make things go wrong.
//! It shows what Booty does. It does not show what a real NetDIMM does.

use anyhow::{Context, bail};
use booty_cabinetd::{
    Config, Service, Timing,
    ping::Ping,
    prepare::{GameFiles, Image, Prepare},
};
use booty_netdimm::pretend::{Behavior, Cabinet};
use booty_proto::{Game, Problem, Request, System, to_line};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, BufRead, Write},
    net::Ipv4Addr,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const OPTIONS: &str = "\
Options, with their defaults:
  --socket PATH    where the door connects (BOOTY_SOCKET, or /tmp/booty-pretend/cabinet.sock)
  --data FOLDER    for cabinet.json (/tmp/booty-pretend). Delete it to start over
  --speed BYTES    taken in per second (2000000, like a real NetDIMM)
  --check SECONDS  the memory check takes (5)
  --prepare SECONDS  preparing takes at least (1)
  --memory MB      in the NetDIMM (512)
  --setup yes|no   tell the service about this cabinet if it knows none (yes)
  --port PORT      of the pretend NetDIMM (any free one)
  --service yes|no with no, only the pretend NetDIMM runs, for a real booty-cabinetd (yes)";

const COMMANDS: &str = "\
Commands:
  off | on         the cabinet's power switch
  battery on|off   keep the game while the power is off
  speed BYTES      per second; 0 is as fast as it can
  check SECONDS    the memory check takes
  break BYTES      drop the connection once, after this much of a game (`break BYTES 2` also breaks the retry)
  bad-check [N]    the next N memory checks fail
  stubborn on|off  a running game does not give way
  silent on|off    it answers pings and nothing else
  drip on|off      its longer answers come in tiny pieces and never end
  stops SECONDS    without a key chip, a game ends after this long; 0 is never
  status           what the cabinet holds
  quit";

/// The real thing, but as slow as a Pi with a slow card.
struct SlowFiles(Duration);

impl Prepare for SlowFiles {
    fn look(&self, game: &Game) -> Result<u64, Problem> {
        GameFiles.look(game)
    }

    fn prepare(
        &self,
        game: &Game,
        cabinet: &booty_proto::Cabinet,
        canceled: &Arc<AtomicBool>,
    ) -> Result<Box<dyn Image>, Problem> {
        let start = Instant::now();
        while start.elapsed() < self.0 && !canceled.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(20));
        }
        GameFiles.prepare(game, cabinet, canceled)
    }
}

/// Only the pretend cabinet ever answers, so the service speaks to no other address.
struct PowerSwitch(Arc<Cabinet>);

impl Ping for PowerSwitch {
    fn ping(&self, address: Ipv4Addr) -> io::Result<bool> {
        Ok(address == Ipv4Addr::LOCALHOST && self.0.is_on())
    }
}

fn options() -> anyhow::Result<HashMap<String, String>> {
    let mut options = HashMap::new();
    let mut arguments = env::args().skip(1);
    while let Some(name) = arguments.next() {
        let known = OPTIONS.lines().any(|line| line.split_whitespace().next() == Some(&name));
        let (true, Some(value)) = (known, arguments.next()) else { bail!("{OPTIONS}\n\n{COMMANDS}") };
        options.insert(name, value);
    }
    Ok(options)
}

fn seconds(text: &str) -> anyhow::Result<Duration> {
    Duration::try_from_secs_f64(text.parse()?).context("not a time")
}

fn is_on(word: &str) -> anyhow::Result<bool> {
    match word {
        "on" | "yes" => Ok(true),
        "off" | "no" => Ok(false),
        _ => bail!("on or off?"),
    }
}

fn command(cabinet: &Cabinet, words: &[&str]) -> anyhow::Result<()> {
    match *words {
        [] => {}
        ["on"] => cabinet.power(true),
        ["off"] => cabinet.power(false),
        ["battery", value] => {
            let value = is_on(value)?;
            cabinet.change(|b| b.battery = value);
        }
        ["speed", value] => {
            let value = value.parse()?;
            cabinet.change(|b| b.speed = Some(value).filter(|speed| *speed > 0));
        }
        ["check", value] => {
            let value = seconds(value)?;
            cabinet.change(|b| b.check_time = value);
        }
        ["break", bytes, ref times @ ..] => {
            let (bytes, times) = (bytes.parse()?, times.first().map_or(Ok(1), |times| times.parse())?);
            cabinet.change(|b| (b.break_after, b.breaks) = (bytes, times));
        }
        ["bad-check", ref times @ ..] => {
            let times = times.first().map_or(Ok(1), |times| times.parse())?;
            cabinet.change(|b| b.bad_checks = times);
        }
        ["stubborn", value] => {
            let value = is_on(value)?;
            cabinet.change(|b| b.stubborn = value);
        }
        ["silent", value] => {
            let value = is_on(value)?;
            cabinet.change(|b| b.silent = value);
        }
        ["drip", value] => {
            let value = is_on(value)?;
            cabinet.change(|b| b.drip = value.then_some(Duration::from_millis(100)));
        }
        ["stops", value] => {
            let value = seconds(value)?;
            cabinet.change(|b| b.stops_after = Some(value).filter(|time| !time.is_zero()));
        }
        ["status"] => {
            println!("on: {}, game: {:?}, received: {}", cabinet.is_on(), cabinet.game(), cabinet.received());
        }
        _ => println!("{COMMANDS}"),
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let options = options()?;
    let option = |name: &str, default: &str| options.get(name).cloned().unwrap_or_else(|| default.to_owned());
    let speed: u64 = option("--speed", "2000000").parse()?;
    let behavior = Behavior {
        speed: Some(speed).filter(|speed| *speed > 0),
        check_time: seconds(&option("--check", "5"))?,
        memory_megabytes: option("--memory", "512").parse()?,
        ..Behavior::default()
    };
    let port: u16 = option("--port", "0").parse()?;
    let cabinet = Arc::new(Cabinet::start(&format!("127.0.0.1:{port}"), behavior)?);
    println!("pretend NetDIMM on {}", cabinet.address());

    let data = PathBuf::from(option("--data", "/tmp/booty-pretend"));
    let socket = env::var("BOOTY_SOCKET").unwrap_or_else(|_| data.join("cabinet.sock").display().to_string());
    let socket = PathBuf::from(option("--socket", &socket));
    let mut service = None;
    if is_on(&option("--service", "yes"))? {
        fs::create_dir_all(&data)?;
        fs::create_dir_all(socket.parent().context("the socket needs a folder")?)?;
        let is_new = !data.join("cabinet.json").exists();
        service = Some(Service::start(Config {
            socket: socket.clone(),
            data,
            network: "127.0.0.1/32".parse()?,
            port: cabinet.address().port(),
            send_timeout: None,
            // Every start of this program stands for switching everything on.
            boot: format!("{:?}", std::time::SystemTime::now()),
            timing: Timing::default(),
            prepare: Arc::new(SlowFiles(seconds(&option("--prepare", "1"))?)),
            ping: Arc::new(PowerSwitch(cabinet.clone())),
            look_inside: false,
        })?);
        if is_new && is_on(&option("--setup", "yes"))? {
            let cabinet = booty_proto::Cabinet {
                name: "Pretend".into(),
                address: "127.0.0.1".into(),
                system: System::Naomi2,
                key_chip: true,
                skip_memory_check: false,
                region: Default::default(),
            };
            UnixStream::connect(&socket)?.write_all(to_line(&Request::SetCabinet { cabinet })?.as_bytes())?;
        }
        println!("service on {}", socket.display());
    }

    for line in io::stdin().lock().lines() {
        let line = line?;
        let words: Vec<&str> = line.split_whitespace().collect();
        if words == ["quit"] {
            return Ok(());
        }
        if let Err(error) = command(&cabinet, &words) {
            println!("{error}\n{COMMANDS}");
        }
    }
    // Started without a keyboard: run until stopped.
    match service {
        Some(service) => service.wait(),
        None => loop {
            thread::park();
        },
    }
    Ok(())
}
