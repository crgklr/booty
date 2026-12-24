# Where the port and its source part ways

Source: `naomi/` and `settings/` of DragonMinded's netboot tools at commit 7283a49, and `binary.py` and
`filebytes.py` of arcadeutils 0.1.11. Both public domain. The judge runs them unmodified on Python 3.13.5.
Each entry names what shows it; `cases.py` and `cases_settings.py` hold the inputs.

## Slips in the source, reproduced

These are what the source does, checked by the judge, and probably not what its author meant.

1. **A slice can miss changes.** `FileBytes[a:b]` never looks in the last 32 KB block of a range that begins in an
   earlier one. Bytes changed there come back unchanged (`filebytes.py` lines 376-392; case "a change in the last block
   of a longer read"). The NetDIMM code reads whole, aligned blocks and is not affected.
   **Booty:** `FileBytes::slice` repeats this. `FileBytes::read_at`, which every byte Booty sends goes through, does not.
2. **Copies of an image share the index of changed blocks.** After one copy is read, another can miss its own changes
   (`filebytes.py` lines 124-139; case "clones share their block index"). `read_at` is not affected.
3. **That index leaves out block -1**, the 32 KB before the file, when a change was made at a negative place
   (`filebytes.py` line 365; found by random cases). `read_at` is not affected.
4. **Assigning nothing to an empty slice crashes** with `UnboundLocalError` (`filebytes.py` `__setitem__`; case
   "edges"). So does writing empty game settings to an EEPROM that is a file. The port answers `Error::EmptyAssignment`.
5. **A grown file cannot be written back twice after a cut**: "Logic error, somehow resized file bigger" (case "cut and
   written back twice"). Writing to another file does not empty that file first (case "a longer file than its clone").
6. **`patch_bytesequence` on a `FileBytes` looks for zeros**, `sentinel` times the length of them, not for the
   sentinel (`rom_patch.py` line 201; fixed cases of `patcher`). The settings program is always plain bytes, so nothing
   Booty does meets it.
7. **Patch files:** offsets below zero count from the end of plain bytes, a place named twice takes the last value, a
   `*` just past the end makes plain bytes longer, and descriptions are turned to lower case (`ODD_LINES`).
   `can_patch` lets some errors about unreadable numbers out instead of answering no.
8. **EEPROM lengths past the end are accepted** when the checksums agree. A write that would not fit then stops at a
   "Logic error!", or "Cannot resize FileBuffer!" when the EEPROM is a file (fixed cases of `eeprom`).
9. **`has_sram` says yes after a failed `put_sram`** (a header with no free place for a section).
10. **In `get_config`, an end of 0 means the end of the data**, and a marker too close to the end of plain bytes is a
    `struct.error` instead of "not found" (fixed cases of `patcher`).
11. **The editor shows the first value listed when the current one is 0**, whichever that is, until a key is pressed; then
    it saves what it showed (`editor.py` line 53).
12. **`sequencetexts` makes the list it is given longer.** The port leaves the caller's list alone; the header is the same.

## Allowed by PARITY.md

13. **A crash, hang or full memory is a typed error.** `Error::Limit` answers these inputs, and only these.
    For the first two `limits.py` decides from the input alone, and the judge counts them in a column of their own:
    - a whole number past 2^127, or a decimal of 1.7e38 or more, that is to become one
    - in a definition file: a range of more than 2^20 values, a 4-byte setting that copies another (4,294,967,296 rules
      in the source), hexadecimal labels longer than 1,024 digits
    - more than 16 MiB of changes laid over one file (`MAX_CHANGED`); the source keeps a Python dictionary entry per byte.
      The judge never reaches this one. A unit test does.
    - replacing a settings program of more than 16 MiB that something else follows, for the same reason; and sizes no
      real file has (a file of 2^63 bytes, a search for more zeros than a 64-bit number can count). Neither is tested.
14. **Errors in reading.** The source takes any error while looking for attached settings as "there are none"
    (`eeprom_info`, `get_eeprom`). The port does the same for errors about the data, but reports a file that cannot be
    read as `Error::Io`. Not compared: the judge has no failing disk.
    A canceled send ends preparing this way too: `cabinetd` hands over a file that stops reading.
15. **Streaming.** `prepare` reads only what its changes need, and `Image` reads the rest as it is sent.

## Decided by the port's types

16. Python takes any object anywhere and finds out later, or never. The port's functions do not accept a wrong one, so the
    errors for those have no counterpart: they are the entries of `unreachable.tsv` about types. Some wrong ones the
    source accepts without an error (87 steps for each seed of the blind exam, `parity/exam`), and a Rust caller cannot
    ask for them:
    - an EEPROM checked against a serial that is not four bytes long (`naomi.eeprom/7`)
    - defaults that are no bytes (`naomi.eeprom/95`)
    - bytes where one number belongs, in an EEPROM (`naomi.eeprom/125`)
    - a number that is no byte: kept in a `FileBytes` and found out when it is read (`arcadeutils.filebytes/33`), or
      looked for in empty data (`naomi.rom_patch/205`)
    - a comparison of two different kinds of condition (`settings.settings/669`)
17. Python prints progress ("Attaching section to a new ROM section..."). The port hands the same lines to a callback as
    `Note`. The judge compares them.
18. Names inside the message about settings a default depends on come out of a Python set, in an order that changes from
    run to run. The port uses the order written. The judge sorts the names on both sides, in that message only.
19. Python text can hold half of a UTF-16 pair; Rust text cannot. No such input is tried.
    **Settings objects are not shared.** In Python two lists can hold the same `Setting`, so reading data with one config
    also changes a `Settings` made by hand from the same objects (12 cases of the exam, the first `settings.settings/319`). In Rust each list
    has its own. `Settings::from_config` does leave the values it read in the config it was given, also after an error,
    and the judge compares that (group `state`).
20. How odd characters are quoted in messages follows the tables of the Python and Rust versions in the build box. The
    judge compares every character (group `unicode`).

**Errors.** The source's own errors keep their words. Python's own are matched by kind, and some kinds are one in the
port: `UnicodeDecodeError` and `UnicodeEncodeError` are `Error::Encoding`, `TypeError` and `AttributeError` are
`Error::Type`, `IndexError` and `KeyError` are told apart only by their text, and whatever the system or a file handle
raises (`OSError`, `io.UnsupportedOperation`, a `ValueError` about a position before the file) is `Error::Io`.
The source's private `_patch_rom` raises "ROM file does not appear to be a Naomi netboot ROM!" and "ROM file does not have
a suitable spot for the patch!". Its two callers catch both and nobody sees them, so the port's private `patch` returns
`None` for both. What the callers raise is the same.

## For the coordinator to decide

21. **The settings editor's window is not ported.** `naomi/settings/editor.py` is a program for a text terminal. Its rules
    are ported (`settings/editor.rs`): which settings can be changed, when others hide them, how the selection moves, what
    is saved. Its drawing, mouse handling, tabs and "Write back changes?" dialog are not, because Booty has its own screens.
    20 items of the inventory are marked "not ported" for this, and 4 more for the empty stand-in that
    `naomi/settings/__init__.py` (lines 22-26) uses where the terminal library is not installed.
22. **Pressing a key on a page with nothing to change** crashes the source (it has no list to look in). In the port nothing
    happens. The judge does not press keys there.

## Booty's own, on top of the port

`plan`, `takes` and `own_settings` are Booty's too. `plan` leaves out a saved choice that the game does not have or does not
let be changed as things are, so that it counts as the default; `parity/rom/images` compares such an image with the source's.

`plan` also asks for more than the source does, so that nothing the board has saved can undo a choice: the
unlocks of Marvel vs. Capcom 2, Capcom vs. SNK 2 and Capcom vs. SNK, and free play in Marvel vs. Capcom 2 and Capcom
vs. SNK Pro, are put into the code as well. Project Justice's unlock is Booty's own; the source has none
(`assets/patches/*_always_*`), and Marvel vs. Capcom 2 and Capcom vs. SNK 2 run as a region of their own
(`src/region.rs`). `crates/cabinetd/tests/service/real_games.rs` takes those bytes back out and compares the rest.

`identify` and `prepare` are not in the source. `prepare` is compared with the source's own way of sending a game
(`netboot/hostutils.py`, `_handle_patches`; groups `send` and `real`) and differs from it on purpose in two ways:

- A patch whose every new byte is already in the file counts as applied. The source refuses it.
- A patch with no changes in it is an error, so that an empty file cannot pass for an unlock.

For Crazy Taxi and Jambo Safari it applies the source's `*_noprotect` patch before attaching anything, which the source's
README tells people to do by hand.
