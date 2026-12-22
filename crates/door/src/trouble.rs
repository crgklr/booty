//! How each problem is laid out and what can be done about it. The words are in ui/say.slint.

use crate::{Act, TroubleLayout};
use booty_proto::Problem;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub layout: TroubleLayout,
    /// The main action, the quiet one, and a third where the layout has room for it.
    pub acts: [Act; 3],
}

/// `None` for problems other screens answer: a busy cabinet shows what it is busy with, and a game for another system
/// says so on its own page.
pub fn plan(problem: &Problem, failures: u32) -> Option<Plan> {
    use TroubleLayout::{Card, Power, Waiting};
    let (layout, acts) = match problem {
        Problem::Busy | Problem::WrongSystem { .. } => return None,
        Problem::FileDamaged | Problem::FileMissing => (Card, [Act::Pick, Act::Back, Act::ShutDown]),
        Problem::TooBig { .. } => (Card, [Act::Pick, Act::Back, Act::None]),
        Problem::UnlockFailed => (Card, [Act::AgainLocked, Act::Back, Act::Pick]),
        // Booty sends it by itself once the cabinet is back, so there is nothing to try again.
        Problem::NeedsPowerCycle => (Power, [Act::Stop, Act::None, Act::None]),
        Problem::CannotReach => (Waiting, [Act::Again, Act::Home, Act::Address]),
        Problem::ConnectionLost | Problem::MemoryCheckFailed | Problem::Other { .. } => {
            (Waiting, [Act::Again, Act::Home, Act::None])
        }
    };
    // The second time in a row, Geese comes.
    if failures < 2 {
        return Some(Plan { layout, acts });
    }
    let quiet = if acts[0] == Act::Pick { Act::Back } else { Act::Pick };
    let quiet = if acts[0] == Act::Stop { Act::None } else { quiet };
    Some(Plan { layout: TroubleLayout::Geese, acts: [acts[0], quiet, Act::None] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_proto::System;

    #[test]
    fn geese_comes_at_the_second_failure_and_stays() {
        let sending = [
            Problem::CannotReach,
            Problem::ConnectionLost,
            Problem::MemoryCheckFailed,
            Problem::NeedsPowerCycle,
            Problem::Other { detail: String::new() },
            Problem::FileDamaged,
            Problem::UnlockFailed,
        ];
        for problem in sending {
            assert_ne!(plan(&problem, 1).unwrap().layout, TroubleLayout::Geese, "{problem:?}");
            for failures in [2, 3, 40] {
                assert_eq!(plan(&problem, failures).unwrap().layout, TroubleLayout::Geese, "{problem:?}");
            }
        }
    }

    #[test]
    fn every_problem_offers_a_way_on() {
        let problems = [
            Problem::FileMissing,
            Problem::FileDamaged,
            Problem::TooBig { needs: 2, has: 1 },
            Problem::UnlockFailed,
            Problem::NeedsPowerCycle,
            Problem::CannotReach,
        ];
        for problem in problems {
            assert_ne!(plan(&problem, 1).unwrap().acts[0], Act::None, "{problem:?}");
        }
        assert_eq!(plan(&Problem::Busy, 1), None);
        assert_eq!(plan(&Problem::WrongSystem { needs: System::Naomi2 }, 1), None);
    }
}
