# How Booty is built

What it must do is in a spec, and how it must look is in design pictures in `reference/`. Neither is in this repository, because they contain game art and private notes. When they disagree, a newer decision by Craig wins, then the design, then the spec.

## Parts

| Crate | Job | Knows nothing about |
|---|---|---|
| `proto` | Messages between the door and the cabinet service | everything else |
| `rom` | Identify a game file; apply unlocks, patches and settings to a copy in memory | network, database, screens |
| `netdimm` | The NetDIMM network protocol, plus a pretend cabinet for tests | games, database, screens |
| `cabinetd` | The cabinet service: one process that owns the cabinet, sending, retries and power-on loading | database, screens |
| `library` | The catalog, the owner's data, and what is in the Games folder | network, screens |
| `door` | The screens, touch, animation and video | how sending or matching works |
| `ui` | What the door and the companion app share: type, colors, lettering, motion, paintings | screens |

Two programs run on the Pi: `booty-cabinetd` and `booty-door`. If the door stops, a send carries on, and the door picks up the true state when it reconnects. Nothing on screen may claim something about the cabinet that `State` does not say.

A failed connection leaves a `NetDimm` unusable, as in the original, so the service makes a new one for each job.

## Places

| Variable | On the Pi | Holds |
|---|---|---|
| `BOOTY_CATALOG` | `/opt/booty/booty.db` | The catalog. Opened read-only, replaced by updates |
| `BOOTY_MEDIA` | `/games/Art` | Downloaded art and clips. Any file may be missing; the app must still look finished |
| `BOOTY_GAMES` | `/games/Games` | The owner's game files. Never written, renamed or deleted |
| `BOOTY_DATA` | `/data` | `owner.db` (favorites, settings, history) and the service's `cabinet.json` |
| `BOOTY_SOCKET` | `/run/booty/cabinet.sock` | The service's socket |
| `BOOTY_CABINET_NETWORK` | `192.168.1.0/24` | The only addresses the service may talk to |

## Rules

1. **Power can go at any instant.** Owner data is SQLite in WAL mode with full sync, or a file written whole to a temporary name, synced, then renamed.
2. **The Pi is never online.** No code on the Pi may reach past the cabinet network. No clock is trusted: order events with a counter, never dates.
3. **Never write to a game file.** Everything is applied to a copy in memory. A game file can be 512 MB and a Pi may have 1 GB: stream from disk with changes laid over it, never hold two copies.
4. **Errors are typed and reach whoever can act.** No swallowed errors, no `unwrap` outside tests unless a comment says why it cannot fail. A damaged game file is a value, not a crash.
5. **All input is hostile:** files, the network, the socket. Bounds-check it all. No panics on bad data.
6. **Never on the drawing thread:** disk, network, decoding, hashing.
7. **Old Pi first (3B+).** Flat color, few overlapping see-through layers, no blur, one video at a time, textures no larger than shown.
8. **NAOMI and NAOMI GD-ROM are one system** everywhere in Booty.
9. No keys, passwords, games, or other people's art in this repository.
10. American English. Words on screen are plain and short. The screen never explains itself or makes excuses.
11. Small modules with one job. Comments say why. No dead code, no "for later" code, no second way to do the same thing.
12. A file at its limit of usefulness gets split; a dependency is added only when it saves real work.

## Working

- `./dev.sh <command>` runs in the build box (Debian 13, the Pi's system). `container/Containerfile` makes it.
- Done means `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` all exit 0 for the crates touched. Check exit codes, not output.
- Tests that need Craig's game files read `BOOTY_TEST_ROMS`, and say they were skipped when it is not set.
- Look at screen changes: run in Xvfb inside the build box, take a picture, compare with `reference/screens`. Never open windows on Craig's desktop.
- A change to `proto` or to another crate's public interface is agreed with the coordinator first.
- Ported code follows `PARITY.md`: the original is the judge, and the score decides.

## Thanks

`rom` and `netdimm` are Rust versions of DragonMinded's public domain netboot tools (commit 7283a49). Each file ported from there says so at the top, and the About screen thanks the author.
