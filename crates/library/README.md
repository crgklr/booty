# booty-library

The catalog, the owner's data and the Games folder. The door holds one `Library`; everything it returns is plain owned data that can go to any thread.

```rust
let library = Arc::new(Library::open(Places::from_env())?);   // only an unusable catalog is an error
let reader = Arc::new(RomReader);                             // reads files with crates/rom
library.scan_in_background(reader, on_step, on_done)?;
```

**Never call it on the drawing thread.** `games`, `systems`, `genres` and `favorites` answer from memory but can wait behind a write; the rest use the disk.

## Scanning

- The shelf is empty until the first scan. `ScanStep::Reading` counts new and changed files, `ScanStep::Ready` means the shelf is usable, and `ScanStep::Fingerprints` may follow. When the scan is done, ask for the shelf again: a fingerprint can change which version a file is.
- Unchanged files (same path, size and modified time) are not opened again.
- Order of clues: titles inside (every region's, and the original game's in a conversion), corrections, fingerprint when versions share a title, serial, file size, filename, and otherwise an unknown game under its filename.
- A title or serial that only one source gives loses to a filename the catalog knows.
- When nothing tells two versions apart, the likelier one is taken. If a different second file has the same clues, it becomes the other version, so both can be played.
- `ReadInside` must give all eight region titles and the serial. `ABC0` may be passed on; the catalog ignores it.
- `ScanReport` lists unknown, damaged, doubled and skipped files. `Err(ScanError)` means the folder could not be read, and the shelf stays as it was.
- A scan also checks which media files are there. Scan again after adding art.

## What to call

| For | Call |
|---|---|
| Systems on Home (only those with games) | `systems()` |
| Games by system, genre, letter, favorites | `games(&Filter)` |
| The list of kinds, with counts | `genres(system)` |
| Pictures for the logo at the start | `splash(most)`: installed games only, in order |
| Who to thank on the About page | `credits()`, with what each gave |
| Letter buttons that each fit one screen | `letter_groups(&games, 16)` |
| One game's page | `page(&key, region)`; `None` if it is not installed. `own_settings(&key, &options, region)` after a choice |
| Favorites | `favorites()`, `set_favorite(&key, on)`, `move_favorite(&key, before)` |
| Random pick, no repeats until all were shown | `random(&Filter)` |
| Options for a send (`booty_proto::Options`) | `options(&key)`, `set_options(&key, &options)` |
| History | `start_play(&key, cabinet)`, `finish_play(id, result, speed)`, `history(most)`, `recent(most)` |
| Cabinets | `cabinets()`, `save_cabinet(&cabinet)`, `remove_cabinet(id)` |
| Settings by name | `setting(name)`, `set_setting(name, value)` |
| For the companion app: which game a file is, before it is in the folder | `recognize(path, filename, &reader)` |
| For the companion app: the art each game's screens can show, with sizes, checksums and where it comes from | `art()` |
| Whether the owner's data is being kept | `owner_health()` |

## Good to know

- `GameKey` names a game for good: `Catalog(id)`, or `File(filename)` for a game the catalog does not know. `booty_proto::Game::id` is the first kind.
- `Game::system` is `None` only for an unknown file that does not say what it is for. Such a game is in the full list and in no system.
- `foot` is 96 wide by 200 high. A narrower spine keeps the height and takes the middle. When it is `None`, use `SystemShelf::foot` or `square` on the system's painting.
- `Clip::start` and `Clip::end` leave out the fades and every black frame. The picture on screen at `start` is a keyframe and is exactly `Clip::poster`. Seek there with `ACCURATE`; nothing is decoded and thrown away. Not with `KEY_UNIT | SNAP_BEFORE`, which snaps to the sound as well and shows the picture before. `SNAP_AFTER` is right for every clip we have, but in one without sound it would skip to the next keyframe, seconds later. An unmeasured clip runs from zero to its end with no poster.
- `Game::still` is the game being played, for where no clip runs; the design's own pick where it made one. While a clip loads, show `Clip::poster` instead.
- The splash's order goes from dark to light and back, so it can repeat and still never jump. Before the first scan it is empty. Crops are already the shape of the space in the B (610 by 554) for the ones the rule chose; the door fits the design's own.
- Crops are fractions of the picture's width and height.
- Craig's paintings are not media files: the door carries them, named by `SystemShelf::slug`. The crops are fractions of the whole painting.
- `GamePage::needs` says what a game asks of the cabinet: `controls` in words, `fit` as `Need`s, `memory_mb`, `runs_on`, `refused_by`, and `note`, a sentence to show. `Game::special` marks a game no normal cabinet can be fitted for; its `note` says why.
- `GamePage::play_style` (`3 on 3 tag`) is shown instead of the number of players. `highlight` is hand-written, for a few games: `Roster`, words in capitals in the design's rows, or `Line`, one sentence to wrap. Everything else is `None`.
- `GamePage::version` tells versions of one game apart (`Export`, `512 MB`), and `version_of` names the main one. Both are games of their own.
- `Game::damaged` means every file of that game is damaged. `GamePage::files[0]` is the file to send.
- `page()` wants the region the cabinet is set to, from the service's `Cabinet`.
- `GamePage::takes` says which options the file to send can be given: `unlock`, `free_play`, `mute_attract`, and `settings`. Offer no others: the service refuses to send a game with one of the first three that it cannot be given. `crates/rom` tries each on the file itself during the scan, and `options()` never has anything the file cannot be given.
- `takes.settings` are the game's own settings, from the definition files of the original tools: `name`, `choices` in order, `default` and `current`. `Region` comes first for the few games that can run as any region (`crates/rom/src/region.rs`): Marvel vs. Capcom 2 starts as USA and Capcom vs. SNK 2 as Japan, whatever the cabinet is. A choice goes into `Options::settings` as name and choice, and `set_options` keeps it. One choice can open or close another (an event has no continues), so call `own_settings()` with the changed options, or `page()` again. A saved choice that is not possible counts as the default and never keeps a game from being sent. Writing any of them, or Marvel vs. Capcom 2's unlock, writes all of them at every boot: what the owner changed in the game's own menu is lost.
- A play left at `Sending` was cut off, or is still going.
- Settings in use now: `theme`, `language`, `auto_unlock` and `free_play` (`1` or `0`): what every game does until its owner says otherwise on its page.

## Files

- `catalog.sql` is the catalog's schema. `booty-next/tools/build_db.py` builds the catalog from it. Version 3; `clips`, `splash`, `page_words`, `roster_words`, `credits` and `credit_gives` were added to it without a new number, because older programs simply do not read them.
- `migrations/N.sql` bring `owner.db` up one version at a time. Never edit one that has shipped.
- `owner.db` is in WAL mode with full sync. Each good start keeps `owner.backup.db`. A damaged database is renamed to `owner.damaged-N.db`, never deleted, and the copy takes its place. If nothing can be saved, Booty runs from memory and `owner_health()` says `NotSaving`.
