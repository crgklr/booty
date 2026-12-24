//! Ties it together: one thread owns the [`Core`], and everything else sends it news.

use crate::{
    Config,
    core::{Client, Core, Do, World},
    find,
    job::{self, Job, JobEvent},
    monitor::Monitor,
    record::{Record, Store},
    server::{self, Asked, Clients},
};
use booty_netdimm::Info;
use booty_proto::{Event, Game, Problem, State};
use std::{
    io,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

enum News {
    Asked(Asked),
    /// From the cabinet at this address.
    Ping(String, bool),
    /// The answer to the look with this number.
    Looked(u64, Option<Info>),
    Job(JobEvent),
    Found(Vec<String>),
    Stop,
}

struct Outside {
    store: Store,
    config: Arc<Config>,
}

impl World for Outside {
    fn save(&mut self, record: &Record) -> io::Result<()> {
        self.store.save(record)
    }

    fn look(&self, game: &Game) -> Result<u64, Problem> {
        self.config.prepare.look(game)
    }
}

/// The running service. Stops when dropped.
pub struct Service {
    news: Sender<News>,
    monitor: Arc<Monitor>,
    clients: Clients,
    socket: PathBuf,
    threads: Vec<JoinHandle<()>>,
}

impl Service {
    pub fn start(config: Config) -> io::Result<Self> {
        let config = Arc::new(config);
        let store = Store::new(&config.data);
        let record = store.load()?;
        let listener = server::bind(&config.socket)?;
        let (news, inbox) = channel();
        let (monitor, clients) = (Arc::new(Monitor::default()), Clients::default());

        let start = Instant::now();
        let outside = Outside { store, config: config.clone() };
        let core = Core::new(outside, config.timing.clone(), record, &config.boot, start.elapsed());
        let mut engine = Engine {
            core,
            config: config.clone(),
            news: news.clone(),
            monitor: monitor.clone(),
            clients: clients.clone(),
            canceled: Arc::default(),
            published: None,
            start,
        };
        // Before anyone can connect, so that everyone is told at once how things are.
        engine.publish();

        let named = |name: &str| thread::Builder::new().name(name.into());
        let mut threads = vec![named("engine").spawn(move || engine.run(&inbox))?];
        let (watcher, sender) = (monitor.clone(), news.clone());
        threads.push(named("monitor").spawn(move || {
            watcher.run(&config, |address, answered| sender.send(News::Ping(address, answered)).is_ok());
        })?);
        let (listening, sender) = (clients.clone(), news.clone());
        let socket = listener.local_addr()?.as_pathname().map(PathBuf::from).unwrap_or_default();
        threads.push(named("listener").spawn(move || {
            server::listen(&listener, &listening, &move |asked| sender.send(News::Asked(asked)).is_ok());
        })?);
        Ok(Service { news, monitor, clients, socket, threads })
    }

    /// Until the service ends, which it does only when it is broken.
    pub fn wait(mut self) {
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                log::error!("a part of the service crashed");
                return;
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // Each of these fails only when that part has ended already.
        let _ = self.news.send(News::Stop);
        self.monitor.stop();
        self.clients.stop();
        let _ = UnixStream::connect(&self.socket);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

struct Engine {
    core: Core<Outside>,
    config: Arc<Config>,
    news: Sender<News>,
    monitor: Arc<Monitor>,
    clients: Clients,
    canceled: Arc<AtomicBool>,
    published: Option<State>,
    start: Instant,
}

impl Engine {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn run(&mut self, inbox: &Receiver<News>) {
        loop {
            let now = self.now();
            let wait = self.core.next_tick(now).saturating_sub(now);
            let (todo, handled) = match inbox.recv_timeout(wait) {
                Ok(News::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(news) => self.hear(news),
                Err(RecvTimeoutError::Timeout) => (vec![], None),
            };
            self.carry_out(todo);
            let todo = self.core.tick(self.now());
            self.carry_out(todo);
            self.publish();
            if let Some(handled) = handled {
                // The client may have left meanwhile.
                let _ = handled.send(());
            }
        }
        // A send must not go on with nobody watching over it.
        self.canceled.store(true, Ordering::Relaxed);
    }

    /// Returns what to do about it, and whom to tell once that is under way.
    fn hear(&mut self, news: News) -> (Vec<Do>, Option<std::sync::mpsc::SyncSender<()>>) {
        let now = self.now();
        let todo = match news {
            News::Asked(asked) => return (self.core.request(asked.client, asked.request, now), Some(asked.handled)),
            News::Ping(address, answered) => {
                // Not from a cabinet that has been replaced since.
                if self.core.cabinet().is_some_and(|cabinet| cabinet.address == address) {
                    self.core.ping(answered, now);
                }
                vec![]
            }
            News::Looked(number, info) => {
                self.core.looked(number, info.as_ref(), now);
                vec![]
            }
            News::Stop => vec![],
            News::Found(addresses) => self.core.found(&addresses),
            News::Job(JobEvent::Touching(saved)) => {
                self.core.touching(now);
                // The job may have been canceled while it waited.
                let _ = saved.send(());
                vec![]
            }
            News::Job(JobEvent::Sending { sent, total, bytes_per_second }) => {
                self.core.sending(sent, total, bytes_per_second);
                vec![]
            }
            News::Job(JobEvent::Checking) => {
                self.core.checking();
                vec![]
            }
            News::Job(JobEvent::Finished(outcome)) => {
                self.core.finished(outcome, now);
                vec![]
            }
        };
        (todo, None)
    }

    fn carry_out(&mut self, todo: Vec<Do>) {
        for item in todo {
            match item {
                Do::Tell(client, event) => self.tell(client, &event),
                Do::Look(number) => self.look(number),
                Do::StartJob(game) => self.start_job(game),
                Do::CancelJob => self.canceled.store(true, Ordering::Relaxed),
                Do::Find(known) => {
                    let (network, port, news) = (self.config.network, self.config.port, self.news.clone());
                    self.spawn("find", move || drop(news.send(News::Found(find::find(network, port, known)))));
                }
            }
        }
    }

    fn tell(&self, client: Client, event: &Event) {
        if let Event::Refused { problem } = event {
            log::info!("refused client {client}: {problem:?}");
        }
        self.clients.tell(client, event);
    }

    fn spawn(&self, name: &str, work: impl FnOnce() + Send + 'static) {
        if let Err(error) = thread::Builder::new().name(name.into()).spawn(work) {
            // No memory for a thread. The service cannot do its job, and a fresh start is the best chance.
            log::error!("could not start {name}: {error}");
            std::process::abort();
        }
    }

    fn look(&self, number: u64) {
        let Some(cabinet) = self.core.cabinet().cloned() else { return };
        let (config, news) = (self.config.clone(), self.news.clone());
        self.spawn("look", move || {
            let info = job::ask(&cabinet, &config, None)
                .inspect_err(|error| log::info!("the cabinet does not answer: {error}"));
            // Fails only when the service has stopped.
            let _ = news.send(News::Looked(number, info.ok()));
        });
    }

    fn start_job(&mut self, game: Game) {
        let Some(cabinet) = self.core.cabinet().cloned() else { return };
        // The last job is done, but may still be asking its game how it runs.
        self.canceled.store(true, Ordering::Relaxed);
        self.canceled = Arc::default();
        // Before the job begins, so a ping never meets a send.
        self.monitor.watch(None);
        let job = Job { cabinet, game, config: self.config.clone(), canceled: self.canceled.clone() };
        let news = self.news.clone();
        // If the service has stopped, the job finds out when it asks to go on.
        self.spawn("job", move || job.run(&|event| drop(news.send(News::Job(event)))));
    }

    fn publish(&mut self) {
        self.monitor.watch(self.core.cabinet().filter(|_| !self.core.is_working()));
        let state = self.core.state(self.now());
        if self.published.as_ref() != Some(&state) {
            self.clients.publish(&Event::State { state: Box::new(state.clone()) });
            self.published = Some(state);
        }
    }
}
