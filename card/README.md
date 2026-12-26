# The SD card

One image, written once with the companion app, and the Pi is Booty. SD cards of 16 GB and up.

```
./card.sh image                # with the real programs from this checkout
./card.sh image --stand-ins    # with small stand-ins, before the real ones are ready
./card.sh update 1.2.0         # a .booty file that updates an SD card already in use
./card.sh update --test        # Test.booty, the development build, for a test on the Pi
./card.sh art                  # build/Art, the pictures and clips to copy onto an SD card
./card.sh test                 # or: test programs | image | grow | repair | boot | old | cuts | update
```

Every test, from a clean checkout, takes 55 to 60 minutes, most of it waiting for a slow pretended Pi:

    ./card.sh image --stand-ins && ./card.sh test

The tests that start the Pi (boot, old, cuts, update) need the image with stand-ins, because they listen for what those say.
If only the compressed image is left, the tests unpack it.

It needs podman (and Python 3 for `art`), about 10 GB of disk and no root. Everything lands in `card/build`, which git
ignores. The build runs in a container that sees this checkout and none of the computer's disks, and only ever writes
to files.

**Keep `card/keys/booty-update.key` safe.** The first build makes it. Only it can sign updates for SD cards written
from that image, and it is not in git. To keep it elsewhere, set `BOOTY_UPDATE_KEY`.

## Writing an SD card

Use the companion app. It makes BOOTY GAMES as large as the SD card. Any other program that writes images works too, but
leaves BOOTY GAMES at 12 GB, whatever the size of the SD card, and nothing makes it larger afterward:

1. Put an SD card of 16 GB or more in the computer and open Raspberry Pi Imager.
2. Choose any Pi, then under the operating system **Use custom**, then `build/booty-<version>.img.xz`.
3. Choose the SD card, **checking its size**, and write. If it asks about settings to apply, say no: Booty ignores them.
4. Take the SD card out and put it back in. Copy games into `Games` on the BOOTY GAMES drive, eject, and move it to the Pi.

## Pictures and clips

Booty works without them, and they are not ours to pass on, so the image never has them. For an SD card of your own:

1. `./card.sh art` copies the files the catalog names from `~/Code/booty-next/media` (or a folder given after `art`) into
   `card/build/Art`, laid out as Booty looks for them: 1,851 files, 1.8 GB. It only reads the media folder, and checks each
   file against the catalog's checksum where there is one (the clips' still pictures have none).
2. Open `card/build/Art`, and copy the three folders inside it into `Art` on the BOOTY GAMES drive: `igdb`, `posters` and
   `screenscraper`. Eject.

Writing erases the whole SD card, favorites included. No script here writes to an SD card.

## What a person sees

| | |
|---|---|
| Windows 10 (1703) and later, 11 | Two drives: **BOOTY GAMES**, and **PI-SYSTEM** which starts the Pi. No "format this disk?" question |
| Older Windows | PI-SYSTEM only: it shows just the first section of a removable SD card |
| Mac | Both, on the desktop and in the Finder's sidebar |
| Linux | Both |

BOOTY GAMES holds `Games`, `Art` and `READ ME.txt`. PI-SYSTEM holds the Pi's files and one named
`GAMES GO IN THE OTHER DRIVE.txt`. Games can be added straight after writing the SD card, before the Pi has ever
started.

Files on the SD card a person may make or edit:

| Where | What | Does |
|---|---|---|
| BOOTY GAMES | `Something.booty` | Updates Booty at the next start |
| BOOTY GAMES | `Test.txt` | Makes each start a test while it is there: see below |
| BOOTY GAMES | `Test.booty` | Runs instead of Booty while it is there: see below |
| BOOTY GAMES | `Logs/Booty log.txt` | Read it: the logs of the last ten starts, the newest first. Not to be edited |
| PI-SYSTEM | `screen.txt` | One `dtoverlay=` line for a small screen on the pins. Part of `config.txt` |
| PI-SYSTEM | `ssh-keys.txt` | Public keys, one a line. Turns on login as `root` at 192.168.1.250. Without it nothing listens |

## How the SD card is laid out

| Section | Type | Size | In the partition table |
|---|---|---|---|
| PI-SYSTEM | FAT32 | 128 MiB | 1 |
| system | squashfs, read-only | up to 640 MiB | no |
| `/data` | ext4 | 512 MiB | no |
| BOOTY GAMES, `/games` | exFAT | the rest, up to 2 TB | 2 |

`layout.env` holds the numbers. They are passed to the kernel on its command line, and `system/start/init` names the
two hidden sections (`booty-card name`) before anything else runs.

**Why two are hidden.** Windows gives Linux sections drive letters on removable SD cards and asks to format them
([one report](https://forums.raspberrypi.com/viewtopic.php?t=13138&start=25)). Saying yes would destroy Booty. A section
that is not in the table cannot be asked about.

**Why PI-SYSTEM comes first.** The Pi 3 reads its first program from the SD card with code fixed in the chip, which needs
an old-style partition table and a FAT section. First is where every Raspberry Pi OS SD card has it. Putting BOOTY first
would only help Windows from before 2017.

**Why exFAT and not FAT32.** The first SD cards had FAT32, and Macs could not open them. macOS 15 reads the whole file
table before it opens a drive, and gives up after 20 seconds. On FAT32 the table for 512 GB is 64 MB, and even the one for
64 GB was too much for an Intel Mac. exFAT has no such table to read, only a map of what is free. That map is one bit for
each cluster, so clusters get larger with the SD card and the map stays under 128 KB: clusters are 128 KB up to 128 GB,
256 KB at 256 GB, 512 KB at 512 GB, and so on. All three systems open exFAT, and it is in the Pi's kernel.

**How it is made.** `booty-card make` lays out BOOTY GAMES and what is on it, for the image. The companion app uses the
same code to lay out the same files again at the size of the SD card. Nothing grows later: exFAT has a map and checksums
that would have to change together, and a power cut in the middle must not cost anyone their games.

**What the Pi writes to it: the text of the log, and nothing else.** `Logs/Booty log.txt` is in the image at its full
size of 8 MB, on blocks of the SD card that hold nothing else. The Pi opens BOOTY GAMES for reading only. To write the log
it looks up where that file's bytes are, and replaces them there. No name, size, date, map or table ever changes. So a
power cut can spoil a line of the log, and not a game or the start. The first line of the file is never written again. If
it is not what it should be, or the drive is marked as pulled out too early, nothing is written.

**The first SD cards, with FAT32,** go on working as they did: BOOTY GAMES grows to fill the SD card at the first start, a
marked one is repaired, and a folder named `Logs` is filled at each start. Growing changes the size in the partition
table, then in BOOTY's spare first sector, then in its first sector, each a single sector synced before the next. Every
start compares the SD card with the sizes, so a cut at any point is finished next time.

**When BOOTY is checked.** Only a computer can leave it untidy, and then it is marked. A marked one is checked and repaired
before it is opened, with `fsck.exfat` or `fsck.vfat`. The mark goes last, so a repair that is cut short is done again. An
unmarked one is opened at once.

## What runs

`booty-card` prepares the sections → `booty-app` chooses which Booty → `booty-cabinetd` → `booty-door`. Whatever goes
wrong in the first two, the others still start. `/run/booty/card.json` says how it went, for the door to show:

| Field | |
|---|---|
| `games` | `ok`, `damaged` (opens, some files may be bad), `unreadable` |
| `data` | `ok`, `temporary` (nothing is remembered after the power goes) |
| `start` | How many times this SD card has started. Use it where a date would be wanted |
| `logs` | `true` if logs were just copied to the Logs folder of a FAT32 SD card |

- The programs run as `booty-cabinet` and `booty-door`. Each can change only its own files in `/data`. The service has
  the 192.168.1.x network, may ping without being root, and has no screen; the door has the screen, touch and decoder and no network.
- A program that stops is started again after a second, forever. If the whole Pi hangs, its watchdog restarts it.
- The door says that it is alive for each frame it is asked to draw (`WATCHDOG=1`, three times a minute). After 60 seconds
  without a word it is stopped and started again. There is no limit to how often: with the screen unplugged it goes on
  for as long as that lasts, and the door is back within about a minute of the screen. The cabinet service runs on
  through all of it. **The first word comes with the first frame, so 60 seconds must be longer than the slowest cold
  start on a Pi 3.** Nobody has measured that yet.
- **Shut Down:** the door runs `systemctl poweroff` and gets our own small `systemctl`, which leaves a file in the door's
  own folder. `booty-power-off` sees it, keeps the log and turns the Pi off. The cabinet service cannot write there,
  and the door can ask for nothing else.
- **Brightness:** only `booty-door` is in the group that may use `/dev/i2c-*`.
- The wired port is 192.168.1.250/24. The NetDIMM keeps the address it has: Booty looks for it at every other 192.168.1 address, and older netboot setups use 192.168.1.1. The cable is the only connection, so it cannot clash with a home network. The range is written in `10-cabinet.network` and again
  in `booty-cabinetd.service`; change both. There is no gateway, DNS, Wi-Fi or Bluetooth.
- Logs are in memory. The last 256 KiB of each of the last ten starts is kept in `/data/system/logs` and in `Booty log.txt` on
  BOOTY GAMES, written after 45 seconds and then every five minutes, so what happens in the last minutes before a cut can be missing. Shut Down
  keeps it first.

Two things make the start look and be shorter. `first-picture` puts the big B on the screen as soon as the screen's driver
is up, and it stays until the door draws the same. `booty-warm.service` loads the graphics driver once while the SD card's
sections are being checked, so that most of what the door needs is in memory by the time it starts.

## Updates

A `.booty` file holds a new `/opt/booty` and a signature. At start it is copied to `/data`, its signature is checked
against the key in the system, and it goes on trial. If it runs for 100 seconds without either program stopping or freezing
it is kept. If one stops, or three starts in a row never get that far, the last good one comes back and that version is
not tried again. The Booty in the read-only system is never replaced, so there is always one to go back to. A door
that stops or falls silent while no screen is connected does not count against an update, and that start is not one
of the three. Before it starts the Pi again to go back, it waits for a game that is on its way to the cabinet.

An update replaces Booty, not the system under it. A new system means writing the SD card again, which erases BOOTY and
`/data`, so favorites would be lost: copy the games off first.

## Trying the door on the Pi

This is how to do what `crates/door/PI-TEST.md` asks for without a login.

1. On the BOOTY GAMES drive, make a text file named `Test.txt` with one setting a line:

       BOOTY_FPS=1
       BOOTY_VIDEO=pixels

   It takes `BOOTY_FPS`, `BOOTY_VIDEO`, `BOOTY_DEV_…` and `SLINT_KMS_ROTATION`, and ignores everything else.
2. For the settings that start with `BOOTY_DEV_`, also copy `build/Test.booty` there (`./card.sh update --test` makes it,
   signed with the same key). It is the door's development build, and plays the games in the top of the `Games` folder.
   `BOOTY_DEV_LIBRARY=big` pretends that every game is there.
3. Put the SD card in the Pi, turn it on, do the test, and use Shut Down. Or wait a minute and pull the plug.
4. In the computer, open `Logs/Booty log.txt`. The newest start comes first. During a test it holds the frame counter
   each second, and about every ten seconds the temperature, `get_throttled`, and what the door and its threads cost in
   percent of one core. At its beginning are the settings, whether `v4l2h264dec` is there, the devices, and what `ddcutil`
   finds.
5. For another way, change `Test.txt` and go to 3. **At the end, delete `Test.txt` and `Test.booty`.** The usual Booty is
   back at the next start; nothing of the test build is kept.

In every start, test or not, the cabinet service asks each game 45 seconds after loading it which BIOS the board has
(`crates/cabinetd/src/bios.rs`), and some games which region they run in and who can be picked (`inside.rs`). A game may
not answer; the log says so. The log also says whether the Pi's power is good, each time that changes.

A test's log is kept up to 4 MiB, which is some hours of the frame counter. `Booty log.txt` holds 8 MB, so after long tests
it has the last one or two. The last ten are in `/data`.

## Choices

- **Raspberry Pi OS's packages, assembled with mmdebstrap.** The same signed packages as Raspberry Pi OS Lite (Trixie),
  without the 635-package general system, its setup questions or its first-start resizing, all of which would have to
  be removed. rpi-image-gen, Raspberry Pi's own builder, is mmdebstrap underneath; its layouts have no hidden sections,
  and it says building on a PC is not formally supported. `build/packages.txt` lists exact
  versions. They are the newest at the time of the build, so two builds weeks apart differ.
- **One kernel** (`kernel8.img`) for the Pi 3, 4 and 5. The Pi 5 has its own, optional, faster one.
- **Our own start code** instead of the usual initramfs: two programs, one module, under 2 MB to load.
- **Video plugins are listed once at build time,** not at each start.

## Other people's work in the image

- **483 packages** from Debian and Raspberry Pi, all freely distributable: the kernel (GPL), systemd, Mesa, GStreamer,
  FFmpeg with x264 and x265 (GPL) and the rest. Each one's license is in the system under `/usr/share/doc`. Anyone who
  hands the image to others must be able to point to the GPL sources, at the versions in `build/packages.txt`.
- **Raspberry Pi's firmware** is closed, and may be passed on for use on a Raspberry Pi. Its license is on PI-SYSTEM.
- **In Booty's programs:** the Rust libraries in `Cargo.lock`; Slint; fonts under the SIL Open Font License.
- **In the catalog:** facts and descriptions gathered from IGDB, ScreenScraper and others. Text only.

There are no games, no downloaded pictures or clips, and no secrets: only the public half of the signing key.

## Notes for the door

- **Turning the screen off when idle:** only the door could switch the HDMI output off, because it owns the display, and
  Slint gives it no way to. So Off is a black picture, with the light at 0 on screens that take it over HDMI.
- **Brightness:** Waveshare's 10.1DP-CAPLCD and 10.1HP-CAPLCD take it over HDMI: `ddcutil setvcp 10 40` for 40%. The door
  does this. The older 10.1" HDMI LCD boards have buttons only. The model is not known yet.
- **Upside down in the door:** Slint reads `SLINT_KMS_ROTATION=180`. Until there is a setting for it, try it with
  `Test.txt`.
- **Without a screen connected** Slint gives up, so the door stops and is tried again each second until there is one.

If the picture is missing on the real screen although the Pi runs, add ` video=HDMI-A-1:1280x800M@60D` (or `1024x600M`, `800x480M`, for such a screen) to the end of the
one line in `cmdline.txt` on PI-SYSTEM. That forces the mode when a screen is slow to say what it is.

## Tests, and what only a real Pi can prove

`./card.sh test` checks the image's sections and files; lays out exFAT from 14 GB to 2 TB and has `fsck.exfat` look at it;
grows FAT32 from 16 GB to 1 TB, cutting the power after every single write and killing the program 200 times at random;
repairs sections pulled out too early, also with the repair cut short; compares BOOTY GAMES byte for byte after power cuts;
pulls the plug while a real Linux copies games to it; and starts the
image in QEMU's Raspberry Pi 3B, pulling the plug during first starts, destroying each section in turn, and giving it
good, damaged, crashing and test updates. It also freezes the door, shuts down from it, and reads `Test.txt`.

QEMU runs the real kernel, start code, system and services. It does not run the Pi's firmware, so `bootcode.bin`,
`start.elf` and `config.txt` are unproven. It has no graphics processor, HDMI, video decoder or real network port, its
watchdog fires the moment it is armed, and its timing means nothing. It has no screen, so one test puts a pretended
"connected" where the kernel would say it.

QEMU's SD card slot sometimes loses a write to BOOTY when busy, and now and then the kernel's SD card driver breaks down
there, and nothing can be read from the SD card any more until the next start. The same writes through a USB SD card
reader have not failed, so the tests that write the most, updates and copies to BOOTY, go that way. We take it for
QEMU's fault, because every Raspberry Pi OS SD card is written this way by this driver, but only a real Pi 3 can settle it.

On the real Pi, in this order:

1. It starts, and nothing shows before the splash. Time from power to splash, with a stopwatch.
2. Picture at 1280x800, touch, and clips playing through the hardware decoder.
3. BOOTY GAMES opens on Windows and a Mac before and after. Eject it, and also pull it out while copying.
4. Twenty power cuts, some in the first ten seconds. `Booty log.txt` has the last ten starts, and BOOTY is still
   sound on a computer afterwards.
5. The NetDIMM answers at its own 192.168.1 address over the real cable.
6. The watchdog: `echo c > /proc/sysrq-trigger` over SSH restarts it (first `sysctl kernel.sysrq=1`).
7. The screen goes dark when idle, and a test's log says whether `ddcutil` finds it. Shut Down turns the Pi off.
8. Everything in `crates/door/PI-TEST.md`, as above. For the door's 60 seconds: time ten
   cold starts from `Starting booty-door` in the log to the splash. If the slowest is over 30 seconds, raise
   `WatchdogSec` in `booty-door.service`, and the 100 seconds in `app-check` with it.
9. The same SD card in a Pi 4 and a Pi 5, if there is one.
