"""Makes four of the companion app's menu sounds in crates/companion/sounds: set, eject, drop and trouble.

Craig chose the others there. So that all of them sound like one machine, these four are made out of four of
those: the same tones, bent, turned around, and laid over each other, at the same 22 kHz and 8 bits.

  ready  swoops up from very low and stays on two notes, 886 and 1060 Hz
  land   is a fan of sweeps that spreads from one low hit
  move   is a short rough tick
  choose starts with a bell at 6800 Hz, and has a zap in it, from 0.62 s on

Run again when one of those four changes:  python3 make_sounds.py [file with all of them, to listen to]
Needs numpy.
"""
import sys
import wave
from pathlib import Path

import numpy as np

RATE = 44100
FOLDER = Path(__file__).resolve().parent.parent / "sounds"


def load(name):
    with wave.open(str(FOLDER / f"{name}.wav")) as file:
        sound = np.frombuffer(file.readframes(file.getnframes()), "<i2") / 32768
    return sound / np.abs(sound).max()


def part(sound, start, end):
    piece = sound[int(start * RATE):int(end * RATE)].copy()
    soft = min(len(piece) // 4, int(0.003 * RATE))
    piece[:soft] *= np.linspace(0, 1, soft)
    piece[-soft:] *= np.linspace(1, 0, soft)
    return piece


def bend(sound, start, end=None):
    """Played at another speed, as a sampler does it: 0.5 is an octave down. From `start` to `end` along the way."""
    end = start if end is None else end
    at, places = 0.0, []
    while at < len(sound) - 1:
        places.append(at)
        at += start + (end - start) * at / len(sound)
    return np.interp(places, np.arange(len(sound)), sound)


def fade(sound, speed):
    return sound * np.exp(-np.arange(len(sound)) / RATE * speed)


def thump(seconds, start, end, speed, decay):
    """The same swoop as at the beginning of `ready`, the other way: down into the deep."""
    t = np.arange(int(seconds * RATE)) / RATE
    return np.sin(2 * np.pi * np.cumsum(end + (start - end) * np.exp(-t * speed)) / RATE) * np.exp(-t * decay)


def mix(*parts):
    """(start in seconds, loudness, sound) ..."""
    out = np.zeros(max(int(at * RATE) + len(sound) for at, _, sound in parts))
    for at, loud, sound in parts:
        first = int(at * RATE)
        out[first:first + len(sound)] += loud * sound
    return out


def save(name, sound, peak):
    sound = np.tanh(1.3 * sound / np.abs(sound).max())
    # Half the rate, averaged so that nothing folds back, and 8 bits, like the others.
    sound = sound[:len(sound) // 2 * 2].reshape(-1, 2).mean(1)
    sound = np.round(sound / np.abs(sound).max() * 127) / 127
    sound = np.interp(np.arange(len(sound) * 2) / 2, np.arange(len(sound)), sound)
    ends = int(0.03 * RATE)
    sound[-ends:] *= np.linspace(1, 0, ends)
    sound *= peak / np.abs(sound).max()
    write(FOLDER / f"{name}.wav", sound)


def write(path, sound):
    with wave.open(str(path), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes((sound * 32767).astype("<i2").tobytes())


def main():
    move, choose, land, ready = (load(name) for name in ("move", "choose", "land", "ready"))
    # The way in, turned around: from the two notes down into the deep.
    out = part(ready, 0.0, 0.26)[::-1]
    # A switch: the bell of `choose`, two octaves down and short, on the tick of `move`.
    bell = part(choose, 0.0, 0.055)
    save("set", mix((0, 0.8, fade(part(move, 0.0, 0.12), 22)), (0, 1.0, fade(bend(bell, 0.25), 16)),
                    (0.07, 0.7, fade(bend(bell, 0.375), 20))), 0.36)
    # A latch lets go, and the SD card shoots up and out: the swoop of `ready`, faster and higher all the way.
    latch = fade(bend(part(land, 0.0, 0.09), 1.6), 30)
    save("eject", mix(
        (0, 1.0, latch), (0.045, 0.7, fade(bend(part(move, 0.0, 0.1), 1.5), 30)),
        (0.05, 1.0, fade(bend(part(ready, 0.02, 0.5), 1.1, 2.6), 6)), (0.16, 0.35, fade(bend(part(choose, 0.0, 0.2), 0.8, 1.2), 14))), 0.42)
    # A fall, and the fan of `land` an octave lower where it hits the ground.
    save("drop", mix(
        (0, 0.6, bend(out, 1.9, 1.3)), (0.13, 1.0, fade(bend(part(land, 0, 0.42), 0.62, 0.5), 3)),
        (0.13, 0.8, thump(0.35, 190, 48, 28, 9))), 0.42)
    # The two notes of `ready`, low and sinking, twice, with the zap of `choose` as their edge.
    notes, zap = part(ready, 0.14, 0.46), fade(bend(part(choose, 0.62, 0.8), 0.6), 14)
    save("trouble", mix(
        (0, 1.0, fade(bend(notes[:int(0.08 * RATE)], 0.53, 0.5), 5)), (0, 0.35, zap),
        (0.19, 1.0, fade(bend(notes[:int(0.2 * RATE)], 0.45, 0.33), 4)), (0.19, 0.35, zap)), 0.42)
    if len(sys.argv) > 1:
        order = ["move", "move", "move", "choose", "back", "set", "eject", "drop", "land", "ready", "trouble"]
        at, parts = 0.0, []
        for name in order:
            with wave.open(str(FOLDER / f"{name}.wav")) as file:
                sound = np.frombuffer(file.readframes(file.getnframes()), "<i2") / 32768
            parts.append((at, 1.0, sound))
            at += 0.16 if name == "move" and len(parts) < 3 else len(sound) / RATE + 0.5
        write(sys.argv[1], np.clip(mix(*parts), -1, 1))


main()
