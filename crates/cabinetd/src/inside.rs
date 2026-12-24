//! What a running game itself says, for the log: which region it runs in and who can be picked. Only in a test start,
//! because a game has to answer the NetDIMM for this, and what each of them does with the question is not known yet.

use booty_netdimm::PeekPoke::{self, Byte, Long, Short};

/// Where a game keeps a value, what it is, and what it should be with the game as Booty sends it by default.
pub(crate) struct Value {
    pub name: &'static str,
    pub at: u32,
    pub size: PeekPoke,
    pub usual: u32,
}

const fn value(name: &'static str, at: u32, size: PeekPoke, usual: u32) -> Value {
    Value { name, at, size, usual }
}

const MVC2: &[Value] = &[
    value("region the library has (0 Japan, 1 USA)", 0x0C34_518C, Long, 1),
    value("region the game uses", 0x0C2D_6FB1, Byte, 1),
    value("characters 0 to 31", 0x0C2D_6FB8, Long, 0xF8FF_FFFF),
    value("characters 32 to 58", 0x0C2D_6FBC, Long, 0x07FF_FFFF),
];
const CVS2: &[Value] = &[
    value("region the library has (0 Japan, 1 USA)", 0x0C29_2E04, Long, 0),
    value("unlock level", 0x0C1D_434F, Byte, 3),
];
const JUSTICE: &[Value] = &[value("characters", 0x0C2E_EC02, Short, 0x1FFF)];

/// By the game's number in the catalog.
pub(crate) fn values(game: Option<i64>) -> &'static [Value] {
    match game {
        Some(146) => MVC2,
        Some(135) => CVS2,
        Some(150) => JUSTICE,
        _ => &[],
    }
}
