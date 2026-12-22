//! The socket. Every client has its own threads and its own mailbox, so one that is slow, silent or hostile harms
//! only itself. The service never waits for any of them.

use crate::core::Client;
use booty_proto::{Event, Problem, Request, to_line};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Duration,
};

const MAX_CLIENTS: usize = 16;
/// The longest message with every setting of a game filled in is far below this.
const MAX_LINE: u64 = 256 * 1024;
/// Answers waiting for a client that does not read them.
const MAX_ANSWERS: usize = 32;
/// A client that takes nothing for this long is gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// A request, and where to say that it has been handled. A client's next request waits for that, so no client can
/// pile up work.
pub struct Asked {
    pub client: Client,
    pub request: Request,
    pub handled: mpsc::SyncSender<()>,
}

#[derive(Default)]
struct Mail {
    /// Only the latest state matters, so a slow client skips the ones it missed.
    state: Option<Arc<str>>,
    answers: VecDeque<Arc<str>>,
    closed: bool,
}

struct Mailbox {
    mail: Mutex<Mail>,
    arrived: Condvar,
    stream: UnixStream,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Everything guarded here is changed in single steps, so it is whole even after a panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Mailbox {
    fn put(&self, change: impl FnOnce(&mut Mail)) {
        let mut mail = lock(&self.mail);
        change(&mut mail);
        if mail.answers.len() > MAX_ANSWERS {
            mail.closed = true;
        }
        self.arrived.notify_one();
    }

    fn close(&self) {
        self.put(|mail| mail.closed = true);
        // Fails only when the client is already gone.
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    fn next(&self) -> Option<Arc<str>> {
        let mut mail = lock(&self.mail);
        loop {
            if mail.closed {
                return None;
            }
            if let Some(line) = mail.answers.pop_front().or_else(|| mail.state.take()) {
                return Some(line);
            }
            mail = self.arrived.wait(mail).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[derive(Default)]
struct Room {
    clients: HashMap<Client, Arc<Mailbox>>,
    state: Option<Arc<str>>,
    last: Client,
    stopped: bool,
}

/// Everyone connected.
#[derive(Clone, Default)]
pub struct Clients(Arc<Mutex<Room>>);

fn line(event: &Event) -> Option<Arc<str>> {
    match to_line(event) {
        Ok(line) => Some(line.into()),
        Err(error) => {
            log::error!("could not write a message: {error}");
            None
        }
    }
}

impl Clients {
    pub fn publish(&self, event: &Event) {
        let Some(line) = line(event) else { return };
        let mut room = lock(&self.0);
        room.state = Some(line.clone());
        for mailbox in room.clients.values() {
            mailbox.put(|mail| mail.state = Some(line.clone()));
        }
    }

    pub fn tell(&self, client: Client, event: &Event) {
        let mailbox = lock(&self.0).clients.get(&client).cloned();
        if let (Some(mailbox), Some(line)) = (mailbox, line(event)) {
            mailbox.put(|mail| mail.answers.push_back(line));
        }
    }

    pub fn stop(&self) {
        let mut room = lock(&self.0);
        room.stopped = true;
        room.clients.drain().for_each(|(_, mailbox)| mailbox.close());
    }

    fn join(&self, stream: UnixStream) -> io::Result<Option<(Client, Arc<Mailbox>)>> {
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let mut room = lock(&self.0);
        if room.stopped || room.clients.len() >= MAX_CLIENTS {
            return Ok(None);
        }
        // In one step with joining, so a client can miss no change.
        let mail = Mail { state: room.state.clone(), ..Mail::default() };
        let mailbox = Arc::new(Mailbox { mail: Mutex::new(mail), arrived: Condvar::new(), stream });
        room.last += 1;
        let client = room.last;
        room.clients.insert(client, mailbox.clone());
        Ok(Some((client, mailbox)))
    }

    fn leave(&self, client: Client) {
        if let Some(mailbox) = lock(&self.0).clients.remove(&client) {
            mailbox.close();
        }
    }
}

/// Take over the socket, unless another service is using it.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "another booty-cabinetd is running"));
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    // The door may run as another user in the same group. Nobody else has business here.
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

/// Accept clients until told to stop. After [`Clients::stop`], one more connection ends this.
pub fn listen(listener: &UnixListener, clients: &Clients, asked: &(impl Fn(Asked) -> bool + Clone + Send + 'static)) {
    for stream in listener.incoming() {
        if lock(&clients.0).stopped {
            return;
        }
        let joined = stream.and_then(|stream| Ok((stream.try_clone()?, clients.join(stream)?)));
        let (stream, client, mailbox) = match joined {
            Ok((stream, Some((client, mailbox)))) => (stream, client, mailbox),
            Ok((_, None)) => {
                log::warn!("too many clients. The newest was turned away.");
                continue;
            }
            Err(error) => {
                log::warn!("a client could not connect: {error}");
                // Out of files or memory, most likely. Trying again at once would only fill the log.
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let (writer_clients, reader_clients, asked) = (clients.clone(), clients.clone(), asked.clone());
        let started = thread::Builder::new().name("client-write".into()).spawn(move || {
            while let Some(line) = mailbox.next() {
                if (&mailbox.stream).write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
            writer_clients.leave(client);
        });
        let started = started.and_then(|_| {
            thread::Builder::new().name("client-read".into()).spawn(move || {
                if let Err(error) = read(stream, client, &reader_clients, &asked) {
                    log::warn!("client {client} was dropped: {error}");
                }
                reader_clients.leave(client);
            })
        });
        if let Err(error) = started {
            log::warn!("a client could not be served: {error}");
            clients.leave(client);
        }
    }
}

fn read(stream: UnixStream, client: Client, clients: &Clients, asked: &impl Fn(Asked) -> bool) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        if stream.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            if line.len() as u64 == MAX_LINE {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "message too long"));
            }
            // Cut off in the middle, so it cannot be trusted to mean what it says.
            return Ok(());
        }
        let request = match serde_json::from_slice(&line) {
            Ok(request) => request,
            Err(error) => {
                let problem = Problem::Other { detail: format!("not a request: {error}") };
                clients.tell(client, &Event::Refused { problem });
                continue;
            }
        };
        let (handled, wait) = mpsc::sync_channel(1);
        if !asked(Asked { client, request, handled }) || wait.recv().is_err() {
            return Ok(());
        }
    }
}
