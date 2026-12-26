//! The cabinet service: one process that owns the cabinet, sending, retries and power-on loading.
//! The door talks to it over a Unix socket with the messages in `booty_proto`.

mod bios;
mod core;
pub mod find;
mod inside;
mod job;
mod link;
mod monitor;
pub mod ping;
pub mod prepare;
mod record;
mod server;
mod service;

pub use service::Service;

use find::CabinetNetwork;
use ping::Ping;
use prepare::Prepare;
use std::{path::PathBuf, sync::Arc, time::Duration};

pub struct Config {
    /// Where the door connects.
    pub socket: PathBuf,
    /// The folder for `cabinet.json`.
    pub data: PathBuf,
    /// Where to look for cabinets.
    pub network: CabinetNetwork,
    /// The NetDIMM's port. Only a pretend cabinet uses another than [`booty_netdimm::PORT`].
    pub port: u16,
    /// Seconds a send may stall. `None` is the usual for the kind of cabinet.
    pub send_timeout: Option<i64>,
    /// Names this start of the computer.
    pub boot: String,
    pub timing: Timing,
    pub prepare: Arc<dyn Prepare>,
    pub ping: Arc<dyn Ping>,
    /// Ask a running game what it made of its options, for the log. Only in a test start.
    pub look_inside: bool,
}

/// How long things take. Tests shorten these.
#[derive(Debug, Clone)]
pub struct Timing {
    /// Before anything is sent, to change your mind.
    pub start_window: Duration,
    /// How long after loading a game someone may still be playing it.
    pub in_use: Duration,
    /// How often the rest of that is saved, for a power cut.
    pub save_in_use_every: Duration,
    pub ping_every: Duration,
    /// Without a key chip, a game stops unless Booty keeps doing this.
    pub reset_timer_every: Duration,
    pub report_every: Duration,
    pub retry_pause: Duration,
    /// A second try waits this long for a cabinet that is still restarting. The original waited 10 seconds.
    pub comeback_limit: Duration,
    /// For one question and its whole answer, however slowly it comes.
    pub question_limit: Duration,
    pub check_every: Duration,
    /// The cabinet may say nothing for this long while it checks its memory.
    pub check_silence: Duration,
    /// Nobody has timed the check on a real cabinet yet. This is far more than users report.
    pub check_limit: Duration,
    /// How long to keep trying to start a game that has been sent.
    pub restart_limit: Duration,
    /// When to look inside a running game: this long after it was loaded, and then this long after the look before.
    pub look_inside_after: Vec<Duration>,
    /// When to look which BIOS the board has: this long after a game was loaded, so that it has started.
    pub look_at_bios_after: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            start_window: Duration::from_secs(3),
            in_use: Duration::from_secs(30 * 60),
            save_in_use_every: Duration::from_secs(60),
            ping_every: Duration::from_secs(1),
            reset_timer_every: Duration::from_secs(5),
            report_every: Duration::from_millis(250),
            retry_pause: Duration::from_secs(1),
            comeback_limit: Duration::from_secs(30),
            question_limit: Duration::from_secs(10),
            check_every: Duration::from_secs(1),
            check_silence: Duration::from_secs(60),
            check_limit: Duration::from_secs(5 * 60),
            restart_limit: Duration::from_secs(15),
            look_inside_after: vec![Duration::from_secs(45), Duration::from_secs(120)],
            look_at_bios_after: Duration::from_secs(30),
        }
    }
}
