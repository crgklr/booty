//! What the cabinet service says, and what the screens may claim because of it.

use booty_proto::{Event, Game, Now, State};
use std::{
    io::{BufRead, BufReader, Read},
    os::unix::net::UnixStream,
    path::PathBuf,
    thread,
    time::Duration,
};

/// No honest message is longer.
const LONGEST_LINE: u64 = 1 << 20;
const TRY_AGAIN: Duration = Duration::from_millis(500);

/// Listens to the service for as long as the door runs, on a thread of its own. `heard` gets every new state,
/// and `None` whenever the service cannot be reached, because then nothing about the cabinet is known.
pub fn listen(socket: PathBuf, heard: impl Fn(Option<State>) + Send + 'static) -> std::io::Result<()> {
    thread::Builder::new().name("cabinet".into()).spawn(move || {
        loop {
            if let Ok(stream) = UnixStream::connect(&socket)
                && let Err(e) = follow(stream, &heard)
            {
                log::warn!("lost the cabinet service: {e}");
            }
            heard(None);
            thread::sleep(TRY_AGAIN);
        }
    })?;
    Ok(())
}

fn follow(stream: impl Read, heard: &impl Fn(Option<State>)) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        if lines.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        match serde_json::from_slice(&line) {
            Ok(Event::State { state }) => heard(Some(*state)),
            Ok(Event::Found { .. } | Event::Refused { .. }) => {}
            Err(e) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        }
    }
}

/// The strip at the bottom of Home.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Strip<'a> {
    OnTheCabinet(&'a Game),
    Loading(&'a Game, u8),
    Checking(&'a Game),
}

/// What the strip may say. Nothing at all unless the service is sure.
pub fn strip(state: Option<&State>) -> Option<Strip<'_>> {
    match &state?.now {
        Now::Loaded { game, .. } => Some(Strip::OnTheCabinet(game)),
        Now::Starting { game, .. } | Now::Preparing { game } => Some(Strip::Loading(game, 0)),
        Now::Sending { game, sent, total, .. } => {
            let percent = sent.saturating_mul(100).checked_div(*total).unwrap_or(0).min(100);
            Some(Strip::Loading(game, percent as u8))
        }
        Now::Checking { game } => Some(Strip::Checking(game)),
        Now::NoCabinet | Now::Unreachable { .. } | Now::Empty | Now::Failed { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_proto::{PowerOn, Problem, System, to_line};
    use std::cell::RefCell;

    fn game() -> Game {
        let (file, options) = ("/games/a.bin".into(), Default::default());
        Game { id: Some(1), title: "A".into(), system: System::Naomi, file, options }
    }

    fn state(now: Now) -> State {
        State { cabinet: None, power_on: PowerOn::Nothing, now }
    }

    #[test]
    fn the_strip_claims_only_what_the_state_says() {
        let g = game();
        assert_eq!(strip(None), None);
        for now in [
            Now::NoCabinet,
            Now::Empty,
            Now::Unreachable { last: Some(game()) },
            Now::Failed { game: game(), problem: Problem::ConnectionLost, failures: 1, still_loaded: None },
        ] {
            assert_eq!(strip(Some(&state(now))), None);
        }
        let loaded = state(Now::Loaded { game: game(), may_be_in_use: true });
        assert_eq!(strip(Some(&loaded)), Some(Strip::OnTheCabinet(&g)));
        let sending = |sent, total| state(Now::Sending { game: game(), sent, total, bytes_per_second: 1 });
        assert_eq!(strip(Some(&sending(64, 100))), Some(Strip::Loading(&g, 64)));
        assert_eq!(strip(Some(&sending(5, 0))), Some(Strip::Loading(&g, 0)));
        assert_eq!(strip(Some(&sending(9, 3))), Some(Strip::Loading(&g, 100)));
        assert_eq!(strip(Some(&sending(100, 100))), Some(Strip::Loading(&g, 100)), "sent is not the same as ready");
    }

    #[test]
    fn bad_messages_end_the_connection_and_never_the_door() {
        let heard = RefCell::new(Vec::new());
        let hear = |s: Option<State>| heard.borrow_mut().push(s);
        let good = to_line(&Event::State { state: Box::new(state(Now::Empty)) }).unwrap();
        assert!(follow(format!("{good}{{nonsense\n").as_bytes(), &hear).is_err());
        assert_eq!(*heard.borrow(), [Some(state(Now::Empty))]);
        assert!(follow(&vec![b'x'; 3 << 20][..], &hear).is_err());
    }
}
