# The companion app

A free desktop app for Mac, Windows and Linux. It makes a Booty SD card, and puts games, art and video on it. The Pi never goes online; this does that work for it.

## What a person does

1. **Make an SD card.** Put in an SD card, pick it, confirm that it will be erased. The app gets the Booty image, writes it, and reads it back.
2. **Add games.** Drop game files on the app, now or any day later with the SD card in. Each is recognized by what is inside, copied to `Games` on BOOTY GAMES, and checked.
3. **The art follows.** For the games on the SD card, and no others, it downloads the art, logos and gameplay video into `Art`.
4. **Eject.** The SD card goes in the Pi, and it works.

Games can go again, too. Point at one and press Remove. The bar along the bottom asks, names the game and says how much room that frees. While it asks, a click on any other game adds it, so ten go as easily as one. Only a yes deletes anything. It is only here that games are removed: Booty on the Pi never deletes one.

Files dragged onto the SD card by hand work too: the app finds games there that have no art yet and gets it.

## Decided

- The catalog of all 174 games ships with the app and in the SD card image. Each time an SD card is opened that has a game without its art, the app asks the site for a newer catalog and then gets the art that is still lacking, so that a game or a picture added later needs no new version of the app. The Pi keeps the one it came with until its next update. ScreenScraper's content is CC BY-NC-SA 4.0 and IGDB's FAQ allows storing and serving its data. Both are credited where people see it.
- No games, art or video ship with anything. The app never downloads games and never says where to find them.
- Each person signs in with their own free ScreenScraper account. Threads, quotas and "closed" answers from ScreenScraper are obeyed. IGDB pictures come from their public image addresses, with no key.
- Booty's ScreenScraper developer login is given to release builds from outside (`BOOTY_SS_DEVID`, `BOOTY_SS_DEVPASSWORD`). It is never in git, a log, an error message or a test. Every build that a person gets has it: getting the art is what the app is for. Only builds for tests go without, and they say that they are for testing.
- A person's own login is kept in the system's keychain, or only for the session where there is none.
- NAOMI GD-ROM games are NAOMI games. No separate section, here or anywhere.
- The look is Booty's. Words are plain and short.

## Parts

| Crate | Job |
|---|---|
| `cardmaker` | Finds SD cards, writes and checks an image, updates, ejects. None of our code runs with administrator rights on Linux and Mac: the system asks for permission (udisks2, authopen) and hands over the one drive, already open. Windows has no such way, so there a small helper does only the writing |
| `outfit` | Knows an SD card: which games are on it, what art they lack. Copies games in, downloads art. Uses `library` and `rom` |
| `companion` | The window. Holds no rules of its own. `flow` says what is on screen, `desk` has the work done, `window` shows it |
| `ui` | Type, colors, lettering, motion and Craig's paintings, shared with the door |

`cardmaker` and `outfit` know nothing about screens. Long work runs off the drawing thread, reports progress, and can be cancelled.

## Building it

A release is told these when it is built, from outside: `BOOTY_NEWEST_URL` and ScreenScraper's two above. The first is the address of a small signed file that names the newest Booty for SD cards, the newest version of this app, their addresses and their checksums (`src/release.rs`). The app reads it when it opens and each time an SD card is opened. Without the address it says that there is nothing to write. To try a release where it was made, that address and those in the file may be `file:///` and a path on this computer. The catalog is inside the program.

`BOOTY_GAMES_URL` is the address of another signed file, which names the newest catalog (`src/newer_games.rs`). `catalog/make.py` gives each changed catalog a higher number. Craig's `publish_games.sh` puts it and Booty's own art (games that neither IGDB nor ScreenScraper has) on `booty-media`.

The app replaces itself with a newer one when the person asks for it in Settings (`src/renew.rs`): the AppImage, the app on a Mac, or through the installer on Windows. It waits until no SD card is being worked on. Where it cannot, it opens the site.

`./dev.sh crates/companion/tools/look.sh` makes a picture of every screen on pretend SD cards (`SIZE=900x600` for the smallest window). The pretend world is behind the `dev` feature, which refuses to be in a release build.

## Packages

A version tag builds them, and nothing else does: `.github/workflows/release.yml`. A push to `main` only runs the tests, on Linux. The steps are in `crates/companion/packaging`, whose `make_icons.py` makes the icons.

The app and the Booty for SD cards have versions of their own. A new version of the app:

1. Set `version` in `crates/companion/Cargo.toml` and push that.
2. Push the tag: `git tag v0.3.0 && git push origin v0.3.0`.
3. Name it in the signed file. Until then nobody's app offers it.

A new Booty for SD cards needs none of that. It is built on Craig's computer and published in a release named `sd-0.3.0`, and the signed file names it and the oldest version of the app that can use it. The app offers it the next time it opens.

The run tests, packs and starts the app on every system, adds the packages to the release, publishes it, and updates [the Homebrew tap](https://github.com/crgklr/homebrew-booty) with the key in the secret `HOMEBREW_TAP_KEY`. With a token in the secret `WINGET_TOKEN` it also asks [winget](https://github.com/microsoft/winget-pkgs) to take the version; Microsoft checks each one before people get it. It stops before that if the tag is not that version.

| System | Package | Runs on |
|---|---|---|
| Mac | `Booty.dmg`: one app for Apple's own chips and Intel's | made for macOS 11 and newer, started on 15 |
| Windows | `Booty-Setup.exe`, which installs `Booty.exe` and the `booty-sd-writer.exe` it needs, for one person | 64-bit Windows, started on Server 2025 |
| Linux | `Booty-x86_64.AppImage` | built on Ubuntu 22.04, so on that, Debian 12, Fedora 36 and anything newer |

Only a version has the ScreenScraper login, from the repository's secrets `BOOTY_SS_DEVID` and `BOOTY_SS_DEVPASSWORD`, and knows where the newest Booty is. A run started by hand makes packages for tests, which stay with the run: they have neither, say so when asked for either, and are never handed to anyone. Whoever has a package with the login in it can dig it out, as with any app.

### Opening one, for testers

Nobody has signed these, so every system warns once. Only go on with a file that came from this project's own page. From a run on GitHub it comes inside one more zip: unpack that first.

**Mac.** Open `Booty.dmg` and drag Booty to Applications.

1. Open Booty. The Mac says that it cannot check it. Press Done, not Move to Trash.
2. Open System Settings, then Privacy & Security, and scroll down to Security.
3. Press Open Anyway next to the line about Booty. It is there for about an hour after step 1.
4. Enter the password of the Mac and confirm. From then on Booty opens like any app.

A Mac run by a school or a company may not allow this. ([Apple's page](https://support.apple.com/guide/mac-help/mh40616/mac))

**Windows.**

1. Open `Booty-Setup.exe`. If a blue window says "Windows protected your PC", press More info, then Run anyway.
2. Press Install. Booty is in the Start menu from then on.
3. When an SD card is written, Windows asks whether "Booty SD Card Writer" may make changes, and says that its publisher is unknown. That is the helper.

Where Smart App Control is on, Windows 11 blocks Booty, and there is no way to let one app through. It can only be turned off for the whole computer, in Windows Security under App & browser control. Do not do that for a test: use another computer. A computer run by a company may not allow Booty either. ([Microsoft on SmartScreen](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation))

**Linux.**

1. Right-click the file, choose Properties, and allow it to run as a program. Or, in a terminal: `chmod +x Booty-x86_64.AppImage`.
2. Open it.

If nothing happens, start it in a terminal and read what it says. It needs `fusermount3` (package `fuse3`) and `libxkbcommon-x11`, which most desktops have. Without the first it still starts with `--appimage-extract-and-run` after its name.

## Rules

1. **Never erase the wrong drive.** Only removable drives are offered, never one that holds the running system or a mounted system folder. Once the drive is open for writing, and just before the first byte, its identity (path, size, model, serial, and the system's count of SD cards put in) is checked again on the open drive itself. Anything different is a refusal. No "show all drives" switch.
2. An SD card pulled out, a full SD card, a lost connection or a quit at any instant leaves something the app can recognize and carry on from. Files are written under a temporary name, synced, checked, then renamed.
3. Making an SD card again erases favorites and games: say so. Updating an SD card is a different act, and keeps them.
4. Everything downloaded is checked against the catalog's checksum when it has one. All input is hostile.
5. A person's own files on their computer are never moved, changed or deleted. A game on the SD card is deleted only when they picked it and said yes. It goes with all its files and its art, but not the art that another game there shows. Its favorite and settings stay on the SD card, for when it is added again.
6. Each game is removed whole or not at all. Its files are renamed first, so it is off the shelf at once, and then deleted. If the SD card comes out in between, the next opening finishes it.

## Sounds

`crates/companion/src/sound.rs` plays the files in `crates/companion/sounds`: one channel, 16 bits, 44100 Hz, each named after when it
plays. A computer without speakers has no sounds and no trouble. Settings has the switch. Craig chose them, except the three that
`tools/make_sounds.py` makes: `settings-button-click`, `files-dropped` and `problem`.
