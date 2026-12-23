# The companion app

A free desktop app for Mac, Windows and Linux. It makes a Booty SD card, and puts games, art and video on it. The Pi never goes online; this does that work for it.

## What a person does

1. **Make an SD card.** Put in an SD card, pick it, confirm that it will be erased. The app gets the Booty image, writes it, and reads it back.
2. **Add games.** Drop game files on the app, now or any day later with the SD card in. Each is recognized by what is inside, copied to `Games` on BOOTY GAMES, and checked.
3. **The art follows.** For the games on the SD card, and no others, it downloads the art, logos and gameplay video into `Art`.
4. **Eject.** The SD card goes in the Pi, and it works.

Files dragged onto the SD card by hand work too: the app finds games there that have no art yet and gets it.

## Decided

- The catalog of all 173 games ships with the app and in the SD card image. ScreenScraper's content is CC BY-NC-SA 4.0 and IGDB's FAQ allows storing and serving its data. Both are credited where people see it.
- No games, art or video ship with anything. The app never downloads games and never says where to find them.
- Each person signs in with their own free ScreenScraper account. Threads, quotas and "closed" answers from ScreenScraper are obeyed. IGDB pictures come from their public image addresses, with no key.
- Booty's ScreenScraper developer login is given to release builds from outside (`BOOTY_SS_DEVID`, `BOOTY_SS_DEVPASSWORD`). It is never in git, a log, an error message or a test. Without it, the app builds and says that art cannot be downloaded in this build.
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

A release is told these when it is built, from outside: `BOOTY_IMAGE_URL`, `BOOTY_IMAGE_SHA256`, `BOOTY_UPDATE_URL`, `BOOTY_UPDATE_SHA256`, `BOOTY_VERSION`, and ScreenScraper's two above. Without the first two it says that there is nothing to write. The catalog is inside the program.

`./dev.sh crates/companion/tools/look.sh` makes a picture of every screen on pretend SD cards (`SIZE=900x600` for the smallest window). The pretend world is behind the `dev` feature, which refuses to be in a release build.

## Rules

1. **Never erase the wrong drive.** Only removable drives are offered, never one that holds the running system or a mounted system folder. Once the drive is open for writing, and just before the first byte, its identity (path, size, model, serial, and the system's count of SD cards put in) is checked again on the open drive itself. Anything different is a refusal. No "show all drives" switch.
2. An SD card pulled out, a full SD card, a lost connection or a quit at any instant leaves something the app can recognize and carry on from. Files are written under a temporary name, synced, checked, then renamed.
3. Making an SD card again erases favorites and games: say so. Updating an SD card is a different act, and keeps them.
4. Everything downloaded is checked against the catalog's checksum when it has one. All input is hostile.
5. A person's own files are never moved, changed or deleted.
