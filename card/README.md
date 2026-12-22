# The card

One image, written once with Raspberry Pi Imager ("Use custom"), and the Pi is Booty. Cards of 16 GB and up.

```
./card.sh image                # with the real programs from this checkout
./card.sh image --stand-ins    # with small stand-ins, before the real ones are ready
./card.sh update 1.2.0         # a .booty file that updates a card already in use
./card.sh test                 # or: test programs | image | grow | repair | boot | cuts | update
```

It needs podman, about 10 GB of disk and no root. Everything lands in `card/build`, which git ignores. The build
runs in a container that sees this checkout and none of the computer's disks, and only ever writes to files.

**Keep `card/keys/booty-update.key` safe.** The first build makes it. Only it can sign updates for cards written
from that image, and it is not in git. To keep it elsewhere, set `BOOTY_UPDATE_KEY`.

## What a person sees

| | |
|---|---|
| Windows 10 (1703) and later, 11 | Two drives: **BOOTY**, and **PI-SYSTEM** which starts the Pi. No "format this disk?" question |
| Older Windows | PI-SYSTEM only: it shows just the first section of a removable card |
| Mac | Both, on the desktop and in the Finder's sidebar |
| Linux | Both |

BOOTY holds `Games`, `Art` and `READ ME.txt`. PI-SYSTEM holds the Pi's files and one named
`GAMES GO IN THE OTHER DRIVE.txt`. Games can be added straight after writing the card, before the Pi has ever
started: BOOTY is already 12 GB then, and fills the card at the first start.

Files on the card a person may make or edit:

| Where | What | Does |
|---|---|---|
| BOOTY | `Something.booty` | Updates Booty at the next start |
| BOOTY | a folder named `Logs` | Is filled with the logs of the last ten starts, at each start while it exists |
| PI-SYSTEM | `screen.txt` | One `dtoverlay=` line for a small screen on the pins. Part of `config.txt` |
| PI-SYSTEM | `ssh-keys.txt` | Public keys, one a line. Turns on login as `root` at 10.77.0.1. Without it nothing listens |

## How the card is laid out

| Section | Type | Size | In the partition table |
|---|---|---|---|
| PI-SYSTEM | FAT32 | 128 MiB | 1 |
| system | squashfs, read-only | up to 640 MiB | no |
| `/data` | ext4 | 512 MiB | no |
| BOOTY, `/games` | FAT32 | the rest, up to 512 GB | 2 |

`layout.env` holds the numbers. They are passed to the kernel on its command line, and `system/start/init` names the
two hidden sections (`booty-card name`) before anything else runs.

**Why two are hidden.** Windows gives Linux sections drive letters on removable cards and asks to format them
([one report](https://forums.raspberrypi.com/viewtopic.php?t=13138&start=25)). Saying yes would destroy Booty. A section
that is not in the table cannot be asked about.

**Why PI-SYSTEM comes first.** The Pi 3 reads its first program from the card with code fixed in the chip, which needs
an old-style partition table and a FAT section. First is where every Raspberry Pi OS card has it. Putting BOOTY first
would only help Windows from before 2017.

**Why FAT32 and not exFAT.** Both open on all three systems, both are in the Pi's kernel, and exFAT's license is no
longer an obstacle (Microsoft published it and Linux has had it since 5.4). FAT32 wins on power cuts: it keeps two
copies of its file table where exFAT keeps one, and it can grow by changing one number. Its limit is 4 GB a file; the
largest game is 512 MB. Windows will not *format* FAT32 above 32 GB in its own window, but reads and writes it at any
size, and Booty's is already formatted. If someone reformats BOOTY as exFAT it still opens, without repairs.

**How it grows.** BOOTY's file table is made for 512 GB from the start, so growing moves nothing and formats nothing.
It changes the size in the partition table, then in BOOTY's spare first sector, then in its first sector, each a single
sector synced before the next. There is no "already done" note: every start compares the card with the sizes, so a cut
at any point is finished next time, and a card copied to a bigger one grows too. An oversized file table is allowed:
[Windows](https://github.com/microsoft/Windows-driver-samples/blob/main/filesys/fastfat/allocsup.c) and
[macOS](https://github.com/apple-oss-distributions/msdosfs) both count clusters from the size and only object when the
table is too *small*. It costs 128 MiB of zeros in the image. A single sector is assumed to be written whole or not at
all, as every file system does.

**When BOOTY is checked.** Booty never writes to it, so only a computer can leave it untidy, and then it is marked.
A marked one is checked and repaired before it is opened. An unmarked one is opened at once.

## What runs

`booty-card` prepares the sections → `booty-app` chooses which Booty → `booty-cabinetd` → `booty-door`. Whatever goes
wrong in the first two, the others still start. `/run/booty/card.json` says how it went, for the door to show:

| Field | |
|---|---|
| `games` | `ok`, `damaged` (opens, some files may be bad), `unreadable` |
| `data` | `ok`, `temporary` (nothing is remembered after the power goes) |
| `start` | How many times this card has started. Use it where a date would be wanted |
| `logs` | `true` if logs were just copied to the Logs folder |

- The programs run as `booty-cabinet` and `booty-door`. Each can change only its own files in `/data`. The service has
  the 10.77.0.x network and no screen; the door has the screen, touch and decoder and no network.
- A program that stops is started again after a second, forever. If the whole Pi hangs, its watchdog restarts it.
- The wired port is 10.77.0.1/24. Set the NetDIMM to 10.77.0.2. There is no gateway, DNS, Wi-Fi or Bluetooth.
- Logs are in memory. The last 256 KiB of each of the last ten starts is kept in `/data/system/logs`, written after 45
  seconds and then every five minutes, so what happens in the last minutes before a cut can be missing.

## Updates

A `.booty` file holds a new `/opt/booty` and a signature. At start it is copied to `/data`, its signature is checked
against the key in the system, and it goes on trial. If it runs for a minute without either program stopping it is
kept. If one stops, or three starts in a row never reach a minute, the last good one comes back and that version is
not tried again. The Booty in the read-only system is never replaced, so there is always one to go back to. A door
that stops while no screen is connected does not count against an update.

An update replaces Booty, not the system under it. A new system means writing the card again, which erases BOOTY and
`/data`, so favorites would be lost: copy the games off first.

## Choices

- **Raspberry Pi OS's packages, assembled with mmdebstrap.** The same signed packages as Raspberry Pi OS Lite (Trixie),
  without the 635-package general system, its setup questions or its first-start resizing, all of which would have to
  be removed. rpi-image-gen, Raspberry Pi's own builder, is mmdebstrap underneath; its layouts have no hidden sections
  or growing shared one, and it says building on a PC is not formally supported. `build/packages.txt` lists exact
  versions. They are the newest at the time of the build, so two builds weeks apart differ.
- **One kernel** (`kernel8.img`) for the Pi 3, 4 and 5. The Pi 5 has its own, optional, faster one.
- **Our own start code** instead of the usual initramfs: two programs, one module, under 2 MB to load.
- **Video plugins are listed once at build time,** not at each start.

## Notes for the door

- **Turning the screen off when idle** has to be done by the door, because it owns the display: turn the HDMI output off
  (DPMS) through the same device it draws with. Most HDMI panels then switch off their light. Nothing outside the door
  can do this while it runs.
- **Brightness:** Waveshare's 10.1DP-CAPLCD and 10.1HP-CAPLCD take it over HDMI: `ddcutil setvcp 10 40` for 40%. The door
  is allowed to run that and `ddcutil` is in the system. The older 10.1" HDMI LCD boards have buttons only. The model
  is not known yet.
- **Upside down in the door:** Slint reads `SLINT_KMS_ROTATION=180`.
- **Without a screen connected** Slint gives up, so the door stops and is tried again each second until there is one.

If the picture is missing on the real screen although the Pi runs, add ` video=HDMI-A-1:1280x800M@60D` to the end of the
one line in `cmdline.txt` on PI-SYSTEM. That forces the mode when a screen is slow to say what it is.
