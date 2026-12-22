//! Messages between the door (the screens) and the cabinet service, one JSON object per line over a Unix socket.
//!
//! The service owns the truth about the cabinet. The door may stop and restart at any time: when it
//! connects, the service sends the current [`State`] at once, and again after every change.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// Socket path when `BOOTY_SOCKET` is not set.
pub const DEFAULT_SOCKET: &str = "/run/booty/cabinet.sock";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Request {
    /// Use this cabinet from now on.
    SetCabinet { cabinet: Cabinet },
    /// Send a game. Refused with [`Problem::Busy`] while another send is running.
    Send { game: Game },
    /// Stop the send in progress. The cabinet is then left with no game.
    Cancel,
    /// The players are done, so replacing the game needs no question.
    FinishedPlaying,
    /// Look for a cabinet on the cabinet network.
    Find,
    /// Choose what loads when the cabinet is switched on.
    SetPowerOn { power_on: PowerOn },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Event {
    State {
        state: Box<State>,
    },
    /// The answer to [`Request::Find`].
    Found {
        addresses: Vec<String>,
    },
    /// A request could not be carried out. The state is unchanged.
    Refused {
        problem: Problem,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cabinet {
    pub name: String,
    pub address: String,
    pub system: System,
    /// A zero key chip is fitted, so games run without Booty resetting the security timer.
    pub key_chip: bool,
    /// Skip the NetDIMM's own memory check after a send.
    pub skip_memory_check: bool,
    /// What the cabinet's BIOS is set to. Cabinets saved before Booty asked count as Japanese, as in the original tools.
    #[serde(default)]
    pub region: Region,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    #[default]
    Japan,
    Usa,
    Export,
    Korea,
    Australia,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    Naomi,
    Naomi2,
    Atomiswave,
    Triforce,
    Chihiro,
}

/// Everything needed to prepare and send one game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// The catalog's game number, or `None` for a file the catalog does not know.
    pub id: Option<i64>,
    pub title: String,
    pub system: System,
    pub file: PathBuf,
    pub options: Options,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Options {
    pub unlock: bool,
    pub free_play: bool,
    pub mute_attract: bool,
    /// The game's own settings, by setting name, for games with a settings definition.
    pub settings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "load", rename_all = "snake_case")]
pub enum PowerOn {
    #[default]
    Nothing,
    LastPlayed,
    Game {
        game: Game,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub cabinet: Option<Cabinet>,
    pub power_on: PowerOn,
    pub now: Now,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Now {
    /// No cabinet has been set up.
    NoCabinet,
    /// Off, unplugged and wrong address all look like this.
    Unreachable {
        last: Option<Game>,
    },
    /// The cabinet answers and holds no game Booty knows of.
    Empty,
    /// The cancel window before anything is sent.
    Starting {
        game: Game,
        replaces: Option<Game>,
    },
    /// Unlocks and settings are being applied to a copy in memory.
    Preparing {
        game: Game,
    },
    Sending {
        game: Game,
        sent: u64,
        total: u64,
        bytes_per_second: u64,
    },
    /// The cabinet is checking its memory.
    Checking {
        game: Game,
    },
    Loaded {
        game: Game,
        may_be_in_use: bool,
    },
    /// `failures` counts tries of this game in a row, so the door can show Geese at two.
    Failed {
        game: Game,
        problem: Problem,
        failures: u32,
        /// The game that was on the cabinet before and still is. `None` when it is gone, when there was none, and
        /// when nobody can tell.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        still_loaded: Option<Game>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum Problem {
    Busy,
    CannotReach,
    FileMissing,
    FileDamaged,
    WrongSystem {
        needs: System,
    },
    TooBig {
        needs: u64,
        has: u64,
    },
    /// The unlock was asked for and could not be applied. Nothing was sent.
    UnlockFailed,
    /// The same for something else the owner asked for.
    OptionFailed {
        option: FailedOption,
    },
    ConnectionLost,
    MemoryCheckFailed,
    /// The running game will not give way. Only turning the cabinet off and on helps.
    NeedsPowerCycle,
    /// Something unexpected. The text is for the log, never for the screen.
    Other {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "option", rename_all = "snake_case")]
pub enum FailedOption {
    FreePlay,
    MuteAttract,
    /// One of the game's own settings.
    Setting {
        name: String,
    },
}

/// One message as a line, newline included.
pub fn to_line<T: Serialize>(message: &T) -> serde_json::Result<String> {
    serde_json::to_string(message).map(|line| line + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Game {
        Game {
            id: Some(146),
            title: "Marvel vs. Capcom 2".into(),
            system: System::Naomi,
            file: "/games/mvc2.bin".into(),
            options: Options { unlock: true, ..Default::default() },
        }
    }

    #[test]
    fn messages_survive_the_trip_on_one_line() {
        let requests = [
            Request::Send { game: game() },
            Request::Cancel,
            Request::Find,
            Request::SetPowerOn { power_on: PowerOn::Game { game: game() } },
        ];
        for request in requests {
            let line = to_line(&request).unwrap();
            assert_eq!(line.matches('\n').count(), 1);
            assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), request);
        }
        let event = Event::State {
            state: Box::new(State {
                cabinet: None,
                power_on: PowerOn::LastPlayed,
                now: Now::Failed {
                    game: game(),
                    problem: Problem::TooBig { needs: 2, has: 1 },
                    failures: 2,
                    still_loaded: None,
                },
            }),
        };
        assert_eq!(serde_json::from_str::<Event>(&to_line(&event).unwrap()).unwrap(), event);
        for option in [FailedOption::MuteAttract, FailedOption::Setting { name: "Region".into() }] {
            let event = Event::Refused { problem: Problem::OptionFailed { option } };
            assert_eq!(serde_json::from_str::<Event>(&to_line(&event).unwrap()).unwrap(), event);
        }
    }

    #[test]
    fn a_cabinet_from_before_regions_is_japanese() {
        let old = r#"{"name":"Den","address":"10.77.0.2","system":"naomi","key_chip":true,"skip_memory_check":false}"#;
        let cabinet: Cabinet = serde_json::from_str(old).unwrap();
        assert_eq!(cabinet.region, Region::Japan);
        let there = Cabinet { region: Region::Australia, ..cabinet };
        assert_eq!(serde_json::from_str::<Cabinet>(&to_line(&there).unwrap()).unwrap(), there);
    }
}
