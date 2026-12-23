<p align="center"><img src="crates/door/assets/booty.png" width="200" alt="Booty"></p>

# Booty

A touchscreen front end for real Sega arcade hardware: NAOMI, NAOMI 2, Atomiswave, Triforce and Chihiro.

It runs on a Raspberry Pi with a touchscreen on the cabinet's door. You browse the games you own, with their art and gameplay video, and tap PLAY. Booty sends the game to the arcade board over a network cable.

**See it: [crgklr.github.io/booty](https://crgklr.github.io/booty/)**

## What it does

- Shows only the games you have, out of the 173 it knows.
- Recognizes a game by what is inside the file, not by its name.
- Lets you browse by system, letter, kind and favorites, or picks one for you.
- Unlocks every character at each send, in games that need it.
- Sets free play and other options, in games that allow it.
- Says so when a game needs a different system from yours.
- Never needs the internet in the cabinet.

## Where it stands

Booty is early. On December 22, 2026, it sent its first games to a real NAOMI, from a Raspberry Pi 3 Model B.

- **Tested on real hardware:** one NAOMI, one Raspberry Pi 3 and one 10-inch 1280x800 touchscreen.
- **Not tested yet:** NAOMI 2, Atomiswave, Triforce and Chihiro hardware, the Raspberry Pi 4 and 5, and smaller screens.
- **No card image to download yet.** You can build one, but it needs the game catalog, which is not in this repository yet: its descriptions come from other sites, and their terms have to be settled first.
- **Planned:** an app for Mac, Windows and Linux that prepares the SD card, and fetches the art and video for your games.

## What you need

- A NAOMI-family arcade board set up for network loading, with a NetDIMM and a zero key chip
- A Raspberry Pi and a touchscreen
- Your own game files

**No games, game art or gameplay video are included, and Booty does not download games.**

## The code

Booty is written in Rust, with [Slint](https://slint.dev) for the screens and GStreamer for video.

| | |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | The parts, and the rules they follow |
| [PARITY.md](PARITY.md) | How the NAOMI tools were moved to Rust and checked against the originals |
| [card/README.md](card/README.md) | The SD card: building, testing and updating it |
| [crates/library/README.md](crates/library/README.md) | The catalog and how games are recognized |

`podman build -t booty-dev container` makes the build box, and `./dev.sh cargo test` runs in it. `dev.sh` expects a folder, named by `BOOTY_ROOT`, with `data` and `media` inside.

Much of the code was written with Claude, an AI model by Anthropic, under Craig's direction.

## Thanks

- **DragonMinded**, whose public domain NAOMI tools Booty's sending, unlocks and settings are ported from. The originals are kept whole in [preserved](preserved).
- **ScreenScraper** and **IGDB**, for game information, art and video.
- Everyone else named on Booty's About screen.

## License

The code is under the [GNU General Public License, version 3](LICENSE). The typefaces are cuts of Archivo, under the [SIL Open Font License](crates/door/assets/fonts/OFL.txt). What is in `preserved` is in the public domain.

The Booty name, the logo and the paintings of the systems are by Craig Keller.

Sega, NAOMI, Atomiswave, Triforce, Chihiro, and the games' names, characters and art belong to their owners. Booty is a fan project, and is not connected to them or endorsed by them.
