# Trying the door on the Pi

Nothing here has run on a Pi yet. Everything measured so far was drawn by a laptop's processor, so it shows that the parts work together, not that a Pi 3B+ is fast enough. This page says what to run, what to look at, and which numbers decide.

## Before

- A Pi 3B+ with the 1280x800 touchscreen on HDMI and its touch cable on USB, and a power supply that does not make it slow down. `vcgencmd get_throttled` must say `0x0` before and after each test.
- `v4l2h264dec` must be there: `gst-inspect-1.0 v4l2h264dec`. If not, `ls -l /dev/video10` and `lsmod | grep bcm2835_codec`.
- The user that runs the door needs the groups `video`, `render` and `input`.
- Two builds: a release, and one with `--profile look --features dev`, which can jump to a screen and stand in for a cabinet. Never leave the second one on the card.
- `SLINT_BACKEND=linuxkms-noseat`. For a screen mounted upside down, `SLINT_KMS_ROTATION=180`; also check that a finger still lands where it touches.

`BOOTY_FPS=1` puts the frame counter on screen once a second:

    60 frames, gap 16 / 17 / 33 ms, draw 4 / 6 / 10 ms, clip 30

`gap` is the time between frames, for half of them, for 95 in 100, and the worst. `draw` is our own part of it. `clip` is the clip's pictures per second. With nothing moving but a clip, 30 frames a second is right: the door draws only when something changes.

The log gets one line for each move and each stay on a screen (every 10 seconds of a long one):

    frames: Shelf moving for 0.9 s, 41 frames, gap 22 / 34 / 96 ms, draw 9 / 21 / 80 ms, clip 24 a second, touch drawn within 61 ms; slowest 96 ms (door 1, draw 80: 2 pictures, a clip began)

`touch drawn within` is the longest a finger waited, from the moment the door heard of it. The slowest frames say how long the door's own code took, how long drawing took, and what else happened: pictures that arrived, a screen that opened, a clip asked for or begun. A slow frame where `door` and `draw` are both small was waiting for the graphics chip.

Still blocks are drawn once and kept as pictures. To see what that is worth on the Pi, do the same moves in the development build with and without `BOOTY_DEV_PLAIN=1`, which draws everything anew, and compare the two sets of lines.

The start is always in the log, with or without the counter, one line for each step (`start: …`): how long after the program began, how much of that its threads were working, and how much came from the card.

## 1. One clip

    BOOTY_FPS=1 BOOTY_DEV_CABINET=empty BOOTY_DEV_SCREEN=page:114 booty-door

| Look at | Good | Not good enough |
|---|---|---|
| Log | `clips reach the screen as textures`, and no line about the processor | `clips will be copied through memory`, or `clips are decoded by the processor from now on` |
| `clip` | 30 (29 to 31) | under 28 |
| `gap`, 95 in 100 | under 36 ms | over 50 ms |
| `top -H` | under 60% of one core for the whole door | over 120% |
| The picture | right colors, 4:3, no green edge, no torn frames | anything else |

Try it with a 640x480 clip (`page:114`), a 960x720 one (`page:18`), and a tall one (`page:213`). Leave each for two minutes: every clip must start again at its end without a black or frozen picture.

Then compare the ways to do it, on the same page:

| | Decoding | Pictures reach the screen |
|---|---|---|
| (nothing) | video hardware | as textures |
| `BOOTY_VIDEO=pixels` | video hardware | copied |
| `BOOTY_VIDEO=software` | processor | as textures |
| `BOOTY_VIDEO=none` | no clips | |

**What decides.** If the first way is good, keep it. If it is not and `pixels` is, use that. If only `software` works, clips up to 640x480 may still do; look at the temperature after ten minutes (`vcgencmd measure_temp`, under 75 °C in the closed door). If none is good, the clips have to be made smaller on the card, and the screens stay as they are.

## 2. Moving while a clip plays

Do these by hand, with the counter on: flick the shelf (`shelf:all`), pull Home from system to system (`home`), tap Random, change the filter on the wall (`wall`), hit PLAY (`page:114`).

- `gap` 95 in 100 at most 20 ms: as designed. Up to 34 ms: it runs at 30 frames a second, which is acceptable if it is even. Over 50 ms: something has to go.
- `draw` well under `gap` means the graphics chip is the limit, not our code. Then the first thing to try is `BOOTY_VIDEO=none` on the same screen: if that cures it, the clip should pause while things move.
- A block must flash white in the same moment the finger lands. This matters more than any number.

## 3. Start

From power to the splash, and from the splash to Home, with a stopwatch and the real card. Watch the B while the library loads: the art must keep flipping. The log's worst `gap` in the second Home slides in should stay under 50 ms. Home is drawn behind the splash for the last second to pay for that early; a hitch during that second is expected.

## 4. When the video hardware fails

With the development build, `BOOTY_DEV_DECODER=missing`, `failing` (after a second), `silent` (never a picture; the door gives up after 3 seconds), `stalling` (loses its pictures after two seconds) and `hanging` (never returns, even when stopped) each put a broken decoder in the place of the real one. Each must end with the clip playing and one line in the log. This works in the build box. It has never been seen with the real driver, so also try the real thing: play clips for an hour, changing games, and look for `clips are decoded by the processor from now on`. One that stops in the middle of a clip is given up after 2 seconds without a picture; the same line in the log on a healthy Pi means that 2 seconds is too short.

## 5. The screen

- Light: `ddcutil setvcp 10 20`, then `ddcutil setvcp 10 100`. The door does exactly this, and needs `/dev/i2c-*`. If the screen does not listen, the door darkens the picture instead, and Off is only black: the lamp stays on. Slint gives us no way to switch the output off.
- Settings, Screen: gameplay after 1 minute, dim after 5, off after 30. A touch on a dim or dark screen must only wake it.
- Shut down: `systemctl poweroff` needs permission for the door's user. Without it the door says that it could not.

## 6. A frozen door

With `WatchdogSec=` in the door's service, systemd starts the door again when it has drawn nothing for that long. The door asks for one frame three times in that time, even on a still screen. The first word goes out with the first frame, so the limit must be longer than the slowest start: time ten cold starts first. With the development build, `BOOTY_DEV_FREEZE=30` stops the drawing thread after 30 seconds: the door must come back by itself. Then pull the screen's cable and its power: if drawing waits for a screen, systemd restarts the door over and over until it is back, which is harmless but must be known.

## 7. The cabinet

Only after all of this, and with the real `booty-cabinetd`: PLAY, cancel in the first three seconds, cancel in the middle, the power switch while sending, a wrong address.

## Write down

For each test: the way it was run, the line from the counter, `top -H`, temperature, `get_throttled`, and what it looked like.
