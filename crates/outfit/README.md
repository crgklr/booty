# booty-outfit

Puts games and their art on a Booty SD card. No screens, and no opinion about them.

```rust
let site = ScreenScraper::new();                            // site.can_download(), site.sign_in(&login)
let card: Box<dyn Outfit> = Box::new(Card::open(folder, &Setup { catalog, cache })?);   // folder: the BOOTY GAMES drive
card.scan(&cancel, &mut |step| ...)?;                       // what is on it, and what art it lacks
card.add(&dropped, &cancel, &mut |step| ...);               // files, folders and zip files
card.fetch_art(Some(&login), &cancel, &mut |step| ...);     // for those games only
card.remove(&games, &cancel, &mut |step| ...);              // every file of each, and its art. Ask first
```

`folder` is the BOOTY GAMES drive, `catalog` the app's `booty.db`, and `cache` a folder of the app's own on this computer.
`pretend::Card`, `pretend::Site` and `pretend::NoSite` are behind the same two traits, `Outfit` and `Site`. The table in
`pretend.rs` lists the names that bring about each result and each problem.

- Call it from a thread of its own. `step` runs on that thread. `shelf()` answers at once from memory.
- One bad file never stops the others. `AddReport::refused` and `ArtReport::without` say what did not work;
  `stopped` says why the rest was not tried. What was finished is on the SD card, and calling again carries on.
- Each problem's text is a plain sentence, ready to show. `size()` writes sizes the way those sentences do.
- `known: false` is a real game file that the catalog does not have. It was added and plays, under its filename, with no art.
- Ask `Site::can_download()` before offering to sign in.

## Games

- A file is a game when it has a NAOMI label inside, or ends in `.bin` and is one the catalog knows. Triforce and Chihiro games
  have no label, so for them the filename or the fingerprint decides.
- It is damaged when it ends before the program its label describes, or when its zip file says so. A file cut off later than that,
  or changed in the middle, looks sound: the catalog has checksums of only a few known files.
- Files go to `Games` under the name they came with, made safe for every system, ending in `.bin`. Nothing there is ever replaced.
- Zip files are read as a stream. Not 7z or RAR.

## Removing games

- A game goes with every file of it, also one that was put there since the last look, and with its art. A picture that another game on the
  SD card shows stays. What is in `Games` and is no game is never touched.
- First its files are renamed to `.booty-part-gone-<catalog number>-...`, all of them or none, and from then on it is off the shelf. Then the
  art is deleted, then those files. If the SD card comes out in between, the number says whose art is still to go, and the next scan ends it.
- A locked SD card is noticed at the first rename, so nothing is lost there. A single file that is marked read-only loses that mark and goes.
- Of two versions that look the same inside, the second is known only by the first being there too. Before that one goes, the second is
  renamed to the filename that the catalog has for it, so that it stays what it is, on the Pi too.
- If the SD card comes out between two files of one game, the game stays, with the file that was not renamed yet.

## Art

- Only what the door shows is downloaded: `Library::art()` says what that is. It lands at its catalog path inside `Art`.
- Every file is written under a temporary name (`.booty-part-...`), synced, read back, compared with the catalog's checksum and
  only then named. So a file with its real name is whole, and a leftover is known for what it is. The next run clears it.
- **When the checksum differs**, ScreenScraper is asked once what the file's checksum is today. If it is not that, the
  download was bad and is tried again, three times in all. If it is, the site has a new edition: a picture is taken when it has the same shape,
  since crops are fractions, and a clip when it has the same size, is long enough and has a bright whole picture at the catalog's start.
  Otherwise it is left out as `Changed`. IGDB's pictures are named by number; another edition is taken when width and height agree.
- **Stills are made here from the clips**: `mp4.rs` finds the picture, OpenH264 decodes it, `jpeg-encoder` writes it. No other
  program is needed. If one cannot be made the clip still comes, and the door does without.
- What will not come is not asked for again until the SD card is opened anew, so it does not eat the day's requests.
- Threads, the day's and the minute's limits and every "closed" answer are obeyed. IGDB's pictures go on when ScreenScraper stops.

## Logins

- Booty's own comes from `BOOTY_SS_DEVID` and `BOOTY_SS_DEVPASSWORD` when this crate is compiled. Without them `can_download()` is false.
  `build.rs` scrambles it with a new key each time, so it is not in the program as plain text. Somebody determined can still
  dig it out; no app can prevent that. GitHub keeps it as a secret of the repository and gives it only to a release run.
- ScreenScraper wants both logins in the address. No address is put in an error or a log. ureq would log it at trace level, so this
  crate turns that level off for the whole program (`max_level_debug` in `Cargo.toml`). A test listens in and checks.

## Tests

A pretend server in `src/tests` answers in the shapes recorded from the real one. Games, pictures and clips in the tests are made up
as they run. With `BOOTY_STILLS=folder`, `BOOTY_CATALOG` and `BOOTY_MEDIA` set, the still of every real clip is made too.

## Building

OpenH264 and the encryption library are compiled from C and C++, so a C++ compiler has to be there: Xcode's tools on a Mac, Visual Studio's on
Windows. A Windows build made with MinGW also needs `libstdc++-6.dll` beside it. OpenH264 is under the BSD license; H.264 itself is covered by
patents, and Cisco's license covers only Cisco's own finished copies.
