//! What the door knows about one game's way to the cabinet, gathered from the states the service sends.
//!
//! The service says what is true now. The screens also need what led there: which game was replaced, whether
//! sending had begun when it stopped, and how far it got.

use booty_proto::{Game, Now, Problem, State};

#[derive(Debug, Clone, PartialEq)]
pub struct Trip {
    pub game: Game,
    /// The game that was on the cabinet when this one started.
    pub replaces: Option<Game>,
    /// Some of it reached the cabinet, and that is the end of the old game.
    pub cleared: bool,
    pub percent: u8,
    /// The owner asked for it to stop.
    pub canceled: bool,
}

/// How a trip ended, for the owner's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Loaded,
    Failed,
    Canceled,
}

/// What the cabinet's own screens show.
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    Loading(Stage),
    Playing(Game),
    /// Nothing is on the cabinet because the owner stopped the send.
    Canceled,
    Failed {
        game: Game,
        problem: Problem,
        failures: u32,
    },
    /// The service cannot say yet what happened to a canceled send.
    Unsure,
    /// Nothing to show: no game on the cabinet and none on the way.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Starting,
    Preparing,
    /// Seconds left, when the speed is known.
    Sending {
        percent: u8,
        seconds: Option<u32>,
    },
    Checking,
}

/// What a new state means for the history: a send began, or one ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    Began,
    Ended(End, Option<u64>),
}

#[derive(Debug, Default)]
pub struct Trips {
    pub last: Option<Trip>,
    under_way: bool,
    speed: Option<u64>,
}

impl Trips {
    pub fn hear(&mut self, state: &State) -> Option<News> {
        match &state.now {
            Now::Starting { game, replaces } => {
                self.new_trip(game, replaces.clone());
                None
            }
            Now::Preparing { game } => {
                self.keep(game);
                None
            }
            Now::Sending { game, sent, total, bytes_per_second } => {
                self.keep(game);
                self.speed = Some(*bytes_per_second).filter(|&speed| speed > 0).or(self.speed);
                let trip = self.last.as_mut()?;
                trip.cleared |= *sent > 0;
                trip.percent = percent(*sent, *total);
                (!std::mem::replace(&mut self.under_way, true)).then_some(News::Began)
            }
            Now::Checking { .. } => None,
            Now::Loaded { .. } => self.end(End::Loaded),
            Now::Failed { game, .. } => {
                self.keep(game);
                self.end(End::Failed)
            }
            Now::Empty if self.last.as_ref().is_some_and(|t| t.canceled) => self.end(End::Canceled),
            Now::NoCabinet | Now::Unreachable { .. } | Now::Empty => None,
        }
    }

    /// The owner asked for the send to stop.
    pub fn cancel(&mut self) {
        if let Some(trip) = &mut self.last {
            trip.canceled = true;
        }
    }

    fn new_trip(&mut self, game: &Game, replaces: Option<Game>) {
        self.last = Some(Trip { game: game.clone(), replaces, cleared: false, percent: 0, canceled: false });
        (self.under_way, self.speed) = (false, None);
    }

    /// The door may have started in the middle of a send.
    fn keep(&mut self, game: &Game) {
        if self.last.as_ref().is_none_or(|t| t.game != *game) {
            self.new_trip(game, None);
        }
    }

    fn end(&mut self, end: End) -> Option<News> {
        std::mem::take(&mut self.under_way).then(|| News::Ended(end, self.speed.take()))
    }

    pub fn view(&self, state: &State) -> View {
        let canceled = self.last.as_ref().filter(|t| t.canceled);
        match &state.now {
            Now::Starting { .. } => View::Loading(Stage::Starting),
            Now::Preparing { .. } => View::Loading(Stage::Preparing),
            Now::Sending { sent, total, bytes_per_second, .. } => View::Loading(Stage::Sending {
                percent: percent(*sent, *total),
                seconds: total
                    .saturating_sub(*sent)
                    .checked_div(*bytes_per_second)
                    .map(|s| s.min(u64::from(u32::MAX)) as u32),
            }),
            Now::Checking { .. } => View::Loading(Stage::Checking),
            Now::Loaded { game, .. } => View::Playing(game.clone()),
            Now::Failed { game, problem, failures, .. } => {
                View::Failed { game: game.clone(), problem: problem.clone(), failures: *failures }
            }
            Now::Empty if canceled.is_some_and(|t| t.cleared) => View::Canceled,
            Now::Unreachable { .. } if canceled.is_some_and(|t| t.cleared) => View::Unsure,
            Now::NoCabinet | Now::Unreachable { .. } | Now::Empty => View::Nothing,
        }
    }
}

pub fn percent(sent: u64, total: u64) -> u8 {
    sent.saturating_mul(100).checked_div(total).unwrap_or(0).min(100) as u8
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
        Now::Sending { game, sent, total, .. } => Some(Strip::Loading(game, percent(*sent, *total))),
        Now::Checking { game } => Some(Strip::Checking(game)),
        Now::NoCabinet | Now::Unreachable { .. } | Now::Empty | Now::Failed { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_proto::{PowerOn, System};

    fn game(id: i64) -> Game {
        let (file, options) = (format!("/games/{id}.bin").into(), Default::default());
        Game { id: Some(id), title: "A".into(), system: System::Naomi, file, options }
    }

    fn state(now: Now) -> State {
        State { cabinet: None, power_on: PowerOn::Nothing, now }
    }

    fn sending(sent: u64, total: u64) -> State {
        state(Now::Sending { game: game(1), sent, total, bytes_per_second: 2 })
    }

    fn starting() -> State {
        state(Now::Starting { game: game(1), replaces: Some(game(2)) })
    }

    #[test]
    fn the_strip_claims_only_what_the_state_says() {
        let g = game(1);
        assert_eq!(strip(None), None);
        for now in [
            Now::NoCabinet,
            Now::Empty,
            Now::Unreachable { last: Some(game(1)) },
            Now::Failed { game: game(1), problem: Problem::ConnectionLost, failures: 1, still_loaded: None },
        ] {
            assert_eq!(strip(Some(&state(now))), None);
        }
        let loaded = state(Now::Loaded { game: game(1), may_be_in_use: true });
        assert_eq!(strip(Some(&loaded)), Some(Strip::OnTheCabinet(&g)));
        assert_eq!(strip(Some(&sending(64, 100))), Some(Strip::Loading(&g, 64)));
        assert_eq!(strip(Some(&sending(5, 0))), Some(Strip::Loading(&g, 0)));
        assert_eq!(strip(Some(&sending(9, 3))), Some(Strip::Loading(&g, 100)));
    }

    #[test]
    fn a_whole_trip_is_told_once() {
        let mut trips = Trips::default();
        assert_eq!(trips.hear(&starting()), None);
        assert_eq!(trips.hear(&state(Now::Preparing { game: game(1) })), None);
        assert!(!trips.last.as_ref().unwrap().cleared, "nothing is lost before sending begins");
        assert_eq!(trips.hear(&sending(1, 100)), Some(News::Began));
        assert_eq!(trips.hear(&sending(64, 100)), None);
        assert_eq!(trips.view(&sending(64, 100)), View::Loading(Stage::Sending { percent: 64, seconds: Some(18) }));
        let trip = trips.last.clone().unwrap();
        assert_eq!((trip.percent, trip.cleared, trip.replaces), (64, true, Some(game(2))));
        let loaded = state(Now::Loaded { game: game(1), may_be_in_use: true });
        assert_eq!(trips.hear(&loaded), Some(News::Ended(End::Loaded, Some(2))));
        assert_eq!(trips.hear(&loaded), None);
    }

    #[test]
    fn a_cancel_before_sending_costs_nothing() {
        let mut trips = Trips::default();
        trips.hear(&starting());
        trips.cancel();
        assert_eq!(trips.hear(&state(Now::Empty)), None);
        assert_eq!(trips.view(&state(Now::Empty)), View::Nothing);
    }

    #[test]
    fn a_cancel_after_it_waits_until_the_cabinet_is_known_to_be_empty() {
        let mut trips = Trips::default();
        trips.hear(&starting());
        trips.hear(&sending(1, 100));
        trips.cancel();
        assert_eq!(trips.view(&state(Now::Unreachable { last: None })), View::Unsure);
        assert_eq!(trips.hear(&state(Now::Empty)), Some(News::Ended(End::Canceled, Some(2))));
        assert_eq!(trips.view(&state(Now::Empty)), View::Canceled);
        trips.hear(&starting());
        assert_eq!(trips.view(&state(Now::Empty)), View::Nothing, "the next game starts clean");
    }

    #[test]
    fn a_door_that_starts_mid_send_picks_it_up() {
        let mut trips = Trips::default();
        assert_eq!(trips.hear(&sending(50, 100)), Some(News::Began));
        assert_eq!(trips.last.as_ref().unwrap().replaces, None);
    }

    #[test]
    fn no_speed_means_no_guess_at_the_time() {
        let now = Now::Sending { game: game(1), sent: 0, total: 100, bytes_per_second: 0 };
        let view = Trips::default().view(&state(now));
        assert_eq!(view, View::Loading(Stage::Sending { percent: 0, seconds: None }));
    }
}
