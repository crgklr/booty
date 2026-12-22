//! The line to the cabinet service: what it says comes in, what the owner asks goes out.

use booty_proto::{Event, Problem, Request, State, to_line};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Duration,
};

/// No honest message is longer.
const LONGEST_LINE: u64 = 1 << 20;
const TRY_AGAIN: Duration = Duration::from_millis(500);
/// The service reads at once. One that does not is hung.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    State(Box<State>),
    /// The answer to a search.
    Found(Vec<String>),
    /// The last request could not be carried out.
    Refused(Problem),
    /// The service cannot be reached, so nothing about the cabinet is known.
    Gone,
}

/// Takes requests from the drawing thread without ever making it wait.
pub struct Service {
    requests: mpsc::Sender<Request>,
}

impl Service {
    #[cfg(feature = "dev")]
    pub fn new(requests: mpsc::Sender<Request>) -> Self {
        Self { requests }
    }

    pub fn ask(&self, request: Request) {
        // The other end lives as long as the door.
        let _ = self.requests.send(request);
    }
}

type Line = Arc<Mutex<Option<UnixStream>>>;

fn lock(line: &Line) -> MutexGuard<'_, Option<UnixStream>> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Connects, and connects again whenever the line is lost, for as long as the door runs. `heard` is called on
/// threads of its own.
pub fn connect(socket: PathBuf, heard: impl Fn(Heard) + Send + Sync + 'static) -> std::io::Result<Service> {
    let (requests, inbox) = mpsc::channel::<Request>();
    let (line, heard) = (Line::default(), Arc::new(heard));
    let (writing, answer) = (line.clone(), heard.clone());
    thread::Builder::new().name("cabinet out".into()).spawn(move || {
        for request in inbox {
            if let Err(e) = say(&mut lock(&writing), &request) {
                log::warn!("the cabinet service did not take {request:?}: {e}");
                // A request that never left cannot be answered by anyone else.
                answer(Heard::Refused(Problem::CannotReach));
            }
        }
    })?;
    thread::Builder::new().name("cabinet in".into()).spawn(move || {
        loop {
            match UnixStream::connect(&socket).and_then(|stream| open(&line, stream)) {
                Ok(stream) => {
                    let end = follow(stream, &*heard);
                    log::warn!("lost the cabinet service: {end:?}");
                    *lock(&line) = None;
                }
                Err(e) => log::debug!("no cabinet service: {e}"),
            }
            heard(Heard::Gone);
            thread::sleep(TRY_AGAIN);
        }
    })?;
    Ok(Service { requests })
}

fn open(line: &Line, stream: UnixStream) -> std::io::Result<UnixStream> {
    stream.set_write_timeout(Some(PATIENCE))?;
    *lock(line) = Some(stream.try_clone()?);
    Ok(stream)
}

fn say(line: &mut Option<UnixStream>, request: &Request) -> std::io::Result<()> {
    let stream = line.as_mut().ok_or(std::io::ErrorKind::NotConnected)?;
    stream.write_all(to_line(request)?.as_bytes())
}

fn follow(stream: impl Read, heard: &(impl Fn(Heard) + ?Sized)) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        if lines.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        heard(match serde_json::from_slice(&line) {
            Ok(Event::State { state }) => Heard::State(state),
            Ok(Event::Found { addresses }) => Heard::Found(addresses),
            Ok(Event::Refused { problem }) => Heard::Refused(problem),
            Err(e) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_proto::{Now, PowerOn};
    use std::{cell::RefCell, os::unix::net::UnixListener};

    fn state(now: Now) -> Box<State> {
        Box::new(State { cabinet: None, power_on: PowerOn::Nothing, now })
    }

    #[test]
    fn bad_messages_end_the_connection_and_never_the_door() {
        let heard = RefCell::new(Vec::new());
        let hear = |h: Heard| heard.borrow_mut().push(h);
        let good = to_line(&Event::State { state: state(Now::Empty) }).unwrap();
        assert!(follow(format!("{good}{{nonsense\n").as_bytes(), &hear).is_err());
        assert_eq!(*heard.borrow(), [Heard::State(state(Now::Empty))]);
        assert!(follow(&vec![b'x'; 3 << 20][..], &hear).is_err());
    }

    #[test]
    fn it_connects_again_after_the_service_restarts() {
        let folder = std::env::temp_dir().join(format!("booty-door-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("cabinet.sock");
        let (send, inbox) = mpsc::channel();
        let service = connect(socket.clone(), move |h| send.send(h).unwrap()).unwrap();
        let next = |wanted: &dyn Fn(&Heard) -> bool| {
            while !wanted(&inbox.recv_timeout(Duration::from_secs(20)).expect("the door stopped listening")) {}
        };
        next(&|h| *h == Heard::Gone);
        service.ask(Request::Cancel);
        next(&|h| *h == Heard::Refused(Problem::CannotReach));
        for _ in 0..2 {
            let listener = UnixListener::bind(&socket).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(to_line(&Event::State { state: state(Now::Empty) }).unwrap().as_bytes()).unwrap();
            next(&|h| *h == Heard::State(state(Now::Empty)));
            service.ask(Request::Find);
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), Request::Find);
            drop((stream, listener));
            std::fs::remove_file(&socket).unwrap();
            next(&|h| *h == Heard::Gone);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
