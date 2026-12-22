//! The pretend cabinet: peer.py's rules for the simulated one, tcp.py's `play` for the real connections.

use crate::{blob, port};
use port::{Network, Stream, Tcp, TcpLink};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    rc::Rc,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Default)]
pub struct Script {
    steps: Vec<Value>,
    at: usize,
    sent: Vec<u8>,
    incoming: Vec<u8>,
    ended: Option<ErrorKind>,
    waited: Duration,
}

pub struct World {
    plans: Vec<Value>,
    next: usize,
    now: Duration,
    looks: u32,
    calls: u32,
    links: Vec<Rc<RefCell<Script>>>,
    real: Option<Tcp>,
    logs: Vec<Arc<Mutex<Vec<u8>>>>,
    threads: Vec<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct Net(Rc<RefCell<World>>);

impl World {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(plans: Vec<Value>, real: bool) -> Net {
        Net(Rc::new(RefCell::new(World {
            plans,
            next: 0,
            now: Duration::from_secs(1_000_000),
            looks: 0,
            calls: 0,
            links: Vec::new(),
            real: real.then(Tcp::default),
            logs: Vec::new(),
            threads: Vec::new(),
        })))
    }
}

impl Net {
    /// Everything each connection sent.
    pub fn finish(&self) -> Vec<Vec<u8>> {
        let mut world = self.0.borrow_mut();
        for thread in world.threads.drain(..) {
            thread.join().unwrap();
        }
        if world.real.is_some() {
            return world.logs.iter().map(|log| log.lock().unwrap().clone()).collect();
        }
        world.links.iter().map(|link| link.borrow().sent.clone()).collect()
    }

    fn budget(&self) {
        let mut world = self.0.borrow_mut();
        world.calls += 1;
        if world.calls > 60_000 {
            drop(world);
            std::panic::panic_any("hang");
        }
    }

    fn pass(&self, time: Duration) {
        self.0.borrow_mut().now += time;
    }

    fn connect_real(&self, ip: &str, timeout: Option<Duration>) -> io::Result<Link> {
        let mut world = self.0.borrow_mut();
        let plan = world.plans.get(world.next).cloned();
        world.next += 1;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let sent = Arc::new(Mutex::new(Vec::new()));
        if plan.is_some() {
            world.logs.push(sent.clone());
        }
        let Some(plan) = plan.filter(|p| p["connect"] != "refused") else {
            drop(listener);
            return Tcp::new(port).connect(ip, timeout).map(Link::Real);
        };
        let link = Tcp::new(port).connect(ip, timeout)?;
        let (conn, _) = listener.accept()?;
        world.threads.push(thread::spawn(move || play(conn, plan["steps"].as_array().unwrap(), &sent)));
        Ok(Link::Real(link))
    }
}

impl Network for Net {
    type Stream = Link;

    fn now(&self) -> Duration {
        let mut world = self.0.borrow_mut();
        if let Some(real) = &world.real {
            return real.now();
        }
        world.now += Duration::from_nanos(100);
        world.looks += 1;
        if world.looks > 400_000 {
            drop(world);
            std::panic::panic_any("hang");
        }
        world.now
    }

    fn connect(&self, ip: &str, timeout: Option<Duration>) -> io::Result<Link> {
        if self.0.borrow().real.is_some() {
            return self.connect_real(ip, timeout);
        }
        let refused = || Err(io::Error::new(ErrorKind::ConnectionRefused, "Connection refused"));
        let mut world = self.0.borrow_mut();
        let Some(plan) = world.plans.get(world.next).cloned() else { return refused() };
        world.next += 1;
        let steps = plan["steps"].as_array().cloned().unwrap_or_default();
        let script = Rc::new(RefCell::new(Script { steps, ..Default::default() }));
        world.links.push(script.clone());
        match plan["connect"].as_str() {
            Some("refused") => refused(),
            Some("timeout") => {
                world.now += timeout.unwrap_or_default();
                Err(io::Error::new(ErrorKind::TimedOut, "timed out"))
            }
            _ => Ok(Link::Pretend { net: self.clone(), script, timeout }),
        }
    }
}

pub enum Link {
    Pretend { net: Net, script: Rc<RefCell<Script>>, timeout: Option<Duration> },
    Real(TcpLink),
}

impl Stream for Link {
    fn set_timeout(&mut self, new: Duration) -> io::Result<()> {
        match self {
            Link::Real(link) => link.set_timeout(new),
            Link::Pretend { timeout, .. } => {
                *timeout = Some(new);
                Ok(())
            }
        }
    }
}

impl Write for Link {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let (net, script) = match self {
            Link::Real(link) => return link.write(data),
            Link::Pretend { net, script, .. } => (net, script),
        };
        net.budget();
        let mut script = script.borrow_mut();
        let mut took = data.len();
        for step in &script.steps {
            let limit = step[1].as_u64().unwrap_or(0) as usize;
            if step[0] == "sendfail" && script.sent.len() >= limit {
                return Err(io::Error::new(ErrorKind::BrokenPipe, "Broken pipe"));
            }
            if step[0] == "sendmax" {
                took = took.min(limit);
            }
        }
        script.sent.extend(&data[..took]);
        Ok(took)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Link {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (net, script, timeout) = match self {
            Link::Real(link) => return link.read(buffer),
            Link::Pretend { net, script, timeout } => (net, script, *timeout),
        };
        net.budget();
        let script = &mut *script.borrow_mut();
        let mut waited = Duration::ZERO;
        while script.incoming.is_empty() {
            match script.ended {
                Some(ErrorKind::UnexpectedEof) => {
                    net.pass(Duration::from_millis(250));
                    return Ok(0);
                }
                Some(kind) => return Err(io::Error::new(kind, "Connection reset by peer")),
                None => {}
            }
            let late = || Err(io::Error::new(ErrorKind::TimedOut, "timed out"));
            let step = script.steps.get(script.at).cloned().unwrap_or(json!(["hang"]));
            match step[0].as_str().unwrap() {
                "sendfail" | "sendmax" => script.at += 1,
                "r" if script.sent.len() as u64 >= step[1].as_u64().unwrap() => script.at += 1,
                "r" | "hang" => {
                    let Some(timeout) = timeout else { std::panic::panic_any("hang") };
                    net.pass(timeout - waited);
                    return late();
                }
                "t" => {
                    let left = Duration::from_secs_f64(step[1].as_f64().unwrap()) - script.waited;
                    if let Some(timeout) = timeout
                        && waited + left >= timeout
                    {
                        script.waited += timeout - waited;
                        net.pass(timeout - waited);
                        return late();
                    }
                    net.pass(left);
                    waited += left;
                    script.waited = Duration::ZERO;
                    script.at += 1;
                }
                "s" => {
                    script.incoming.extend(blob(&step[1]));
                    script.at += 1;
                }
                "eof" => {
                    script.ended = Some(ErrorKind::UnexpectedEof);
                    script.at += 1;
                }
                "rst" => {
                    script.ended = Some(ErrorKind::ConnectionReset);
                    script.at += 1;
                }
                other => panic!("unknown step {other}"),
            }
        }
        let n = buffer.len().min(script.incoming.len());
        buffer[..n].copy_from_slice(&script.incoming[..n]);
        script.incoming.drain(..n);
        Ok(n)
    }
}

/// Follow the steps, then read until the other side closes.
fn play(mut conn: TcpStream, steps: &[Value], sent: &Mutex<Vec<u8>>) {
    conn.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut alive = true;
    let mut read = |conn: &mut TcpStream, until: u64| {
        let mut buffer = vec![0; 65536];
        while alive && (sent.lock().unwrap().len() as u64) < until {
            let got = conn.read(&mut buffer).unwrap_or(0);
            alive = got > 0;
            sent.lock().unwrap().extend(&buffer[..got]);
        }
    };
    for step in steps {
        match step[0].as_str().unwrap() {
            "r" => read(&mut conn, step[1].as_u64().unwrap()),
            "t" => thread::sleep(Duration::from_secs_f64(step[1].as_f64().unwrap())),
            // The port may have hung up already; what it then answers is what counts.
            "s" => drop(conn.write_all(&blob(&step[1]))),
            "eof" => drop(conn.shutdown(Shutdown::Write)),
            "rst" => {
                socket2::SockRef::from(&conn).set_linger(Some(Duration::ZERO)).unwrap();
                return;
            }
            other => panic!("unknown step {other}"),
        }
    }
    read(&mut conn, u64::MAX);
}
