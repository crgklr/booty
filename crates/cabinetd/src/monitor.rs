//! Watches the cabinet: a ping now and then, and the security timer for cabinets without a key chip.
//! Has its own thread, so nothing a client or a screen does can hold it up.

use crate::{Config, job::reset_timer};
use booty_proto::Cabinet;
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Instant,
};

#[derive(Default)]
struct Watch {
    /// `None` when there is nothing to watch, or while a send owns the cabinet.
    cabinet: Option<Cabinet>,
    stop: bool,
}

#[derive(Default)]
pub struct Monitor {
    watch: Mutex<Watch>,
    changed: Condvar,
}

impl Monitor {
    fn lock(&self) -> MutexGuard<'_, Watch> {
        // The watch is replaced whole, never left half changed.
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn watch(&self, cabinet: Option<&Cabinet>) {
        let mut watch = self.lock();
        if watch.cabinet.as_ref() != cabinet {
            watch.cabinet = cabinet.cloned();
            self.changed.notify_all();
        }
    }

    pub fn stop(&self) {
        self.lock().stop = true;
        self.changed.notify_all();
    }

    /// `report` gets the address and whether it answered. It returns false once nobody listens.
    pub fn run(&self, config: &Arc<Config>, report: impl Fn(String, bool) -> bool) {
        let mut last_reset: Option<Instant> = None;
        // Without a cable every ping fails the same way, once a second: said once is enough.
        let mut said = String::new();
        loop {
            let cabinet = {
                let watch = self.lock();
                if watch.stop {
                    return;
                }
                watch.cabinet.clone()
            };
            if let Some(cabinet) = &cabinet {
                let answered = match cabinet.address.parse().map(|address| config.ping.ping(address)) {
                    Ok(Ok(answered)) => {
                        said.clear();
                        answered
                    }
                    Ok(Err(error)) => {
                        let error = error.to_string();
                        if error != said {
                            log::error!("cannot ping: {error}");
                            said = error;
                        }
                        false
                    }
                    // The service checks addresses before it accepts them.
                    Err(_) => false,
                };
                let due = last_reset.is_none_or(|at| at.elapsed() >= config.timing.reset_timer_every);
                if answered && !cabinet.key_chip && due {
                    last_reset = Some(Instant::now());
                    // On the side, so a cabinet that hangs here cannot look as if it stopped answering pings.
                    let (cabinet, config) = (cabinet.clone(), config.clone());
                    let reset = thread::Builder::new().name("timer".into());
                    if let Err(error) = reset.spawn(move || reset_timer(&cabinet, &config)) {
                        log::error!("could not reset the security timer: {error}");
                    }
                }
                if !report(cabinet.address.clone(), answered) {
                    return;
                }
            }
            let watch = self.lock();
            if !watch.stop && watch.cabinet == cabinet {
                // Woken early, it simply looks again.
                drop(self.changed.wait_timeout(watch, config.timing.ping_every));
            }
        }
    }
}
