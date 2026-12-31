<a href="https://crgklr.github.io/booty/"><img src="docs/booty-banner.png" width="100%" alt="Booty: netboot loader for NAOMI arcade systems. NAOMI, NAOMI 2, Atomiswave, Triforce, Chihiro."></a>

# Booty

A netboot loader for NAOMI arcade systems, on a touchscreen: NAOMI, NAOMI 2, Atomiswave, Triforce and Chihiro.

It runs on a Raspberry Pi with a touchscreen on the cabinet's door. You browse the games you own, with their art and gameplay video, and tap PLAY. Booty sends the game to the arcade board over a network cable.

**See it move: [crgklr.github.io/booty](https://crgklr.github.io/booty/)**

| | |
|---|---|
| <img src="https://crgklr.github.io/booty-media/readme/home.webp" width="100%" alt="The first screen: the systems you have games for, with how many"> | <img src="https://crgklr.github.io/booty-media/readme/shelf.webp" width="100%" alt="Games stand side by side like books. Marvel vs. Capcom 2 is open and playing, with a PLAY button"> |
| **Pick a system** | **Flip through your games** |
| <img src="https://crgklr.github.io/booty-media/readme/game.webp" width="100%" alt="The page of Marvel vs. Capcom 2, with its video, who is in it, and PLAY"> | <img src="https://crgklr.github.io/booty-media/readme/options.webp" width="100%" alt="The options of a game: characters unlocked, difficulty, free play and attract sound"> |
| **See what is in it** | **Set it up from the door** |
| <img src="https://crgklr.github.io/booty-media/readme/sending.webp" width="100%" alt="A game on its way to the cabinet: 64 percent, 51 seconds to go"> | <img src="https://crgklr.github.io/booty-media/readme/playing.webp" width="100%" alt="EYES UP: the game is on the cabinet"> |
| **Send it** | **Play** |

## What it does

- Shows only the games you have, out of the 173 it knows.
- Recognizes a game by what is inside the file, not by its name.
- Lets you browse by system, letter, kind and favorites, or picks one for you.
- Unlocks every character at each send, in games that need it.
- Sets free play and other options, in games that allow it.
- Says so when a game needs a different system from yours.
- Never needs the internet in the cabinet.

## Get it

| | Download | Or |
|---|---|---|
| **Mac** | [Booty.dmg](https://github.com/crgklr/booty/releases/latest/download/Booty.dmg), for macOS 11 and newer | `brew install --cask crgklr/booty/booty` |
| **Windows** | [Booty-Setup.exe](https://github.com/crgklr/booty/releases/latest/download/Booty-Setup.exe), for Windows 10 and 11 | |
| **Linux** | [Booty-x86_64.AppImage](https://github.com/crgklr/booty/releases/latest/download/Booty-x86_64.AppImage), for Ubuntu 22.04, Debian 12, Fedora 36 and newer | |

Mac and Windows warn you the first time, because Booty is not signed by a registered developer. [The Booty page](https://crgklr.github.io/booty/#get) says what to press.

## The Booty app

An app for Mac, Windows and Linux that gets the SD card ready for the Pi:

- Makes the SD card.
- Copies your games to it when you drop them on the window, and recognizes each one by what is inside.
- Downloads their art and gameplay video while the next games copy, with your own free ScreenScraper account.
- Removes the games you pick, one or many, when you need the room.

<img src="https://crgklr.github.io/booty-media/readme/app.webp" width="100%" alt="The Booty app: games stand side by side on an SD card, with one open and playing, a block that says Drop games here, and Eject">

[COMPANION.md](COMPANION.md) has the details.

## Where it stands

Booty is early. On December 22, 2026, it sent its first games to a real NAOMI, from a Raspberry Pi 3 Model B.

- **Tested on real hardware:** one NAOMI, one Raspberry Pi 3 and one 10-inch 1280x800 touchscreen, with version 0.3.5. Booty also draws for 1024x600 and 800x480 touchscreens, which nobody has tried on real ones yet.
- **Not tested yet:** NAOMI 2, Atomiswave, Triforce and Chihiro hardware, the Raspberry Pi 4 and 5, and real 1024x600 and 800x480 touchscreens.
- **The Booty app is new.** It has made real SD cards on Linux. Nobody has made one on a Mac or a Windows PC yet. If something goes wrong, [open an issue](https://github.com/crgklr/booty/issues/new/choose).

## What you need

- A NAOMI-family arcade board set up for network loading, with a NetDIMM and a zero key chip
- A Raspberry Pi and a touchscreen (see below)
- A network cable between the two
- An SD card of 16 GB or more
- Your own game files
- A free ScreenScraper account, for the art and video

### If something goes wrong

1. If it happened on the cabinet, press **Shut down** in Booty's settings there, wait until it says you can unplug the Pi, and put the SD card in your computer.
2. Open the Booty app, press the black bar with the logo at the left to open its settings, then press **Report a problem**.
3. A folder opens with `Booty report.txt` in it, and so does a form in your browser. Say what you did and what you saw, and drag the file onto the form.

You need a GitHub account to send the form. The report says which computer, Pi and NetDIMM you have, and what Booty did. It leaves out your user name, your ScreenScraper login and serial numbers. Anyone can read what you post.

No Booty app at hand? The Pi's part is `Booty log.txt`, in the **Logs** folder of the **BOOTY GAMES** drive.

### Touchscreens

Works with Waveshare HDMI touchscreens that are **capacitive** and connect by USB or USB-C. Booty picks the right resolution by itself.

Only the 10.1DP-CAPLCD has been tested. The others should work, because they connect the same way and have a resolution Booty supports, but nobody has tried them yet. If you do, [say how it went](https://github.com/crgklr/booty/issues).

**1280 × 800**

| Screen | Size | Price (2026) | Notes |
|---|---|---|---|
| [10.1DP-CAPLCD](https://www.waveshare.com/10.1dp-caplcd.htm) | 10.1" | $78.99 | **Tested** |
| [10.1HP-CAPLCD Monitor](https://www.waveshare.com/10.1hp-caplcd-monitor.htm) | 10.1" | $96.99 | Metal case |
| [10.1inch HDMI LCD (B)](https://www.waveshare.com/10.1inch-hdmi-lcd-b-with-case.htm) | 10.1" | $110.99 | Case and stand |
| [8DP-CAPLCD](https://www.waveshare.com/8dp-caplcd.htm) | 8" | $73.99 |  |
| [8HP-CAPLCD Monitor](https://www.waveshare.com/8hp-caplcd-monitor.htm) | 8" | $93.99 | Metal case |
| [7EP-CAPLCD](https://www.waveshare.com/7ep-caplcd.htm) | 7" | $78.99 |  |
| [7EP-CAPLCD Monitor](https://www.waveshare.com/7ep-caplcd-monitor.htm) | 7" | $88.99 | Metal case |

**1024 × 600**

| Screen | Size | Price (2026) | Notes |
|---|---|---|---|
| [10.1inch HDMI LCD (E)](https://www.waveshare.com/10.1inch-hdmi-lcd-e.htm) | 10.1" | $92.99 |  |
| [7HP-CAPQLED](https://www.waveshare.com/7hp-capqled.htm) | 7" | $62.99 |  |
| [7inch HDMI LCD (H)](https://www.waveshare.com/7inch-hdmi-lcd-h.htm) | 7" | $47.99 |  |
| [7inch HDMI LCD (H) with case](https://www.waveshare.com/7inch-hdmi-lcd-h-with-case.htm) | 7" | $53.99 | Case |
| [5DP-CAPLCD-H or 5DP-CAPLCD-B](https://www.waveshare.com/5dp-caplcd.htm) | 5" | $46.99 to $54.99 | Not the G on the same page; that one is resistive |

**800 × 480**

| Screen | Size | Price (2026) | Notes |
|---|---|---|---|
| [5inch HDMI LCD (H)](https://www.waveshare.com/5inch-hdmi-lcd-h.htm) | 5" | $52.99 | Not the slimmed-down V4 |

Give the touchscreen its own 5V power. Running it from the Pi's USB port can make it go black.

Check the name before you buy: Waveshare's resistive screens are called nearly the same, and touch does not work on them.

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

- **Ezechiel**, whose [PiDimBoot](https://gitlab.com/ezechiel/pidimboot) showed what this could be.
- **DragonMinded**, whose public domain NAOMI tools Booty's sending, unlocks and settings are ported from. The originals are kept whole in [preserved](preserved).
- **ScreenScraper** and **IGDB**, for game information, art and video.
- Everyone else named on Booty's About screen.

## License

The code is under the [GNU General Public License, version 3](LICENSE). The typefaces are cuts of Archivo, under the [SIL Open Font License](crates/ui/assets/fonts/OFL.txt). What is in `preserved` is in the public domain. The catalog's content is under [CC BY-NC-SA 4.0](catalog/README.md).

The Booty name, the logo and the paintings of the systems are by Craig Keller.

Sega, NAOMI, Atomiswave, Triforce, Chihiro, and the games' names, characters and art belong to their owners. Booty is a fan project, and is not connected to them or endorsed by them.
