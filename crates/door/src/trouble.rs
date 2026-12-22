//! How each problem is laid out and what can be done about it. The words are in ui/say.slint.

use crate::{Act, TroubleLayout};
use booty_proto::Problem;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub layout: TroubleLayout,
    /// The main action, the quiet one, and a third where the layout has room for it.
    pub acts: [Act; 3],
}

pub fn plan(problem: &Problem, failures: u32) -> Plan {
    use TroubleLayout::{Card, Power, Waiting};
    let (layout, acts) = match problem {
        Problem::FileDamaged | Problem::FileMissing => (Card, [Act::Pick, Act::Back, Act::ShutDown]),
        Problem::TooBig { .. } | Problem::WrongSystem { .. } => (Card, [Act::Pick, Act::Back, Act::None]),
        Problem::UnlockFailed | Problem::OptionFailed { .. } => (Card, [Act::AgainWithout, Act::Back, Act::Pick]),
        // Booty sends it by itself once the cabinet is back, so there is nothing to try again.
        Problem::NeedsPowerCycle => (Power, [Act::Stop, Act::None, Act::None]),
        Problem::CannotReach => (Waiting, [Act::Again, Act::Home, Act::Address]),
        Problem::Busy | Problem::ConnectionLost | Problem::MemoryCheckFailed | Problem::Other { .. } => {
            (Waiting, [Act::Again, Act::Home, Act::None])
        }
    };
    // The second time in a row, Geese comes.
    if failures < 2 {
        return Plan { layout, acts };
    }
    let quiet = if acts[0] == Act::Pick { Act::Back } else { Act::Pick };
    let quiet = if acts[0] == Act::Stop { Act::None } else { quiet };
    Plan { layout: TroubleLayout::Geese, acts: [acts[0], quiet, Act::None] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use booty_proto::{FailedOption, System};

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
            Problem::OptionFailed { option: FailedOption::FreePlay },
        ];
        for problem in sending {
            assert_ne!(plan(&problem, 1).layout, TroubleLayout::Geese, "{problem:?}");
            for failures in [2, 3, 40] {
                assert_eq!(plan(&problem, failures).layout, TroubleLayout::Geese, "{problem:?}");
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
            Problem::OptionFailed { option: FailedOption::FreePlay },
            Problem::NeedsPowerCycle,
            Problem::CannotReach,
            Problem::Busy,
            Problem::WrongSystem { needs: System::Naomi2 },
        ];
        for problem in problems {
            assert_ne!(plan(&problem, 1).acts[0], Act::None, "{problem:?}");
        }
    }
}
