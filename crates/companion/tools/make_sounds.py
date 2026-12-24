"""Makes crates/companion/sounds: the menu sounds of the companion app, all of them Booty's own.

They are drawn from numbers here, in the manner of the arcade boards of the time: two-operator FM, short noise, and a
sample rate of 22 kHz with hard steps. Nothing is taken from any game.

Run again only to change them:  python3 make_sounds.py [folder for other cursors to compare]
Needs numpy.
"""
import sys
import wave
from pathlib import Path

import numpy as np

RATE = 44100
OUT = Path(__file__).resolve().parent.parent / "sounds"
noise = np.random.default_rng(1998)


def time(seconds):
    return np.arange(int(seconds * RATE)) / RATE


def glide(start, end, t, speed):
    """A pitch that falls or rises from one to the other, as a running phase."""
    return 2 * np.pi * np.cumsum(end + (start - end) * np.exp(-t * speed)) / RATE


def fm(seconds, start, end, ratio, index, bright, decay, speed=60.0):
    """One FM voice. `index` is how harsh it starts, `bright` how fast that goes, `decay` how fast it all goes."""
    t = time(seconds)
    phase = glide(start, end, t, speed)
    return np.sin(phase + index * np.exp(-t * bright) * np.sin(phase * ratio)) * np.exp(-t * decay)


def hiss(seconds, low, high, decay):
    """Noise between two pitches."""
    n = int(seconds * RATE)
    spectrum = np.fft.rfft(noise.standard_normal(n))
    pitch = np.fft.rfftfreq(n, 1 / RATE)
    spectrum[(pitch < low) | (pitch > high)] = 0
    sound = np.fft.irfft(spectrum, n)
    return sound / np.abs(sound).max() * np.exp(-time(seconds) * decay)


def mix(*parts):
    """(start in seconds, loudness, sound) ..."""
    out = np.zeros(max(int(at * RATE) + len(sound) for at, _, sound in parts))
    for at, loud, sound in parts:
        first = int(at * RATE)
        out[first:first + len(sound)] += loud * sound
    return out


def save(path, sound, peak):
    sound = np.tanh(1.6 * sound / np.abs(sound).max())
    # An old board: half the rate, each value held for two, and 10 bits.
    sound = np.repeat(sound[::2], 2)
    sound = np.round(sound * 511) / 511
    ends = min(len(sound), int(0.006 * RATE))
    sound[-ends:] *= np.linspace(1, 0, ends)
    sound *= peak / np.abs(sound).max()
    with wave.open(str(path), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes((sound * 32767).astype("<i2").tobytes())


def blade():
    return mix((0, 0.8, hiss(0.012, 3000, 10000, 260)), (0, 1.0, fm(0.075, 2300, 1480, 1.41, 5, 70, 52)),
               (0, 0.5, fm(0.04, 520, 240, 1, 1.5, 90, 95)))


def blip():
    return mix((0, 0.7, fm(0.028, 1175, 1175, 2, 1.8, 20, 30)), (0.022, 1.0, fm(0.06, 1760, 1760, 2, 1.8, 40, 55)))


def snap():
    return mix((0, 1.0, hiss(0.05, 900, 6000, 95)), (0, 0.9, fm(0.05, 1500, 260, 1, 2.5, 80, 70, 110)))


CURSORS = {"1-blade": blade, "2-blip": blip, "3-snap": snap}


def chord(at, loud, seconds, decay, *notes):
    return [(at, loud, fm(seconds, note, note, 1, 2.6, 9, decay)) for note in notes]


def main():
    OUT.mkdir(exist_ok=True)
    # The cursor moves to another game, SD card or key.
    save(OUT / "move.wav", blade(), 0.34)
    # A choice: a hit with a ring on it.
    save(OUT / "choose.wav", mix(
        (0, 1.0, hiss(0.07, 1200, 9000, 55)), (0, 1.0, fm(0.16, 420, 90, 1, 3, 40, 24, 45)),
        (0.012, 0.75, fm(0.34, 1318.5, 1318.5, 3.5, 3.2, 14, 13)), (0.012, 0.45, fm(0.34, 1975.5, 1975.5, 1.41, 2, 18, 15))), 0.55)
    # One step back.
    save(OUT / "back.wav", mix(
        (0, 0.9, fm(0.07, 988, 880, 2, 2.4, 40, 34)), (0.05, 1.0, fm(0.13, 587, 494, 2, 2.4, 30, 26))), 0.38)
    # Files let go over the window: they fall in and hit the ground.
    save(OUT / "drop.wav", mix(
        (0, 0.55, fm(0.11, 1900, 260, 1, 1.2, 8, 6, 22)), (0.09, 1.0, hiss(0.09, 200, 5000, 48)),
        (0.09, 1.3, fm(0.24, 260, 58, 1, 2.2, 30, 15, 35))), 0.6)
    # A copied game lands in its place on the shelf: a coin.
    save(OUT / "land.wav", mix(
        (0, 0.5, hiss(0.02, 2500, 9000, 160)), (0, 0.8, fm(0.08, 1318.5, 1318.5, 3.01, 1.6, 20, 18)),
        (0.065, 1.0, fm(0.42, 1975.5, 1975.5, 3.01, 1.6, 9, 9.5))), 0.4)
    # The shelf opens, or something is finished: a short run up to a chord.
    save(OUT / "ready.wav", mix(
        (0, 0.6, fm(0.1, 659.3, 659.3, 1, 2.6, 18, 20)), (0.075, 0.6, fm(0.1, 880, 880, 1, 2.6, 18, 20)),
        (0.15, 0.7, fm(0.1, 1108.7, 1108.7, 1, 2.6, 18, 20)), (0.225, 0.5, hiss(0.16, 3000, 10000, 22)),
        (0.225, 0.9, fm(0.3, 220, 110, 1, 3, 20, 9, 30)), *chord(0.225, 0.5, 0.75, 5.2, 880, 1108.7, 1318.5, 1760)), 0.5)
    # It did not work.
    save(OUT / "trouble.wav", mix(
        (0, 1.0, fm(0.15, 233, 220, 1.03, 4, 6, 10)), (0.15, 1.0, fm(0.34, 165, 147, 1.03, 4, 5, 9))), 0.5)
    if len(sys.argv) > 1:
        # The same six steps with each cursor, a second apart.
        steps = [0, 0.11, 0.21, 0.30, 0.38, 0.70]
        beats = [(n * 1.6 + at, 1.0, make()) for n, make in enumerate(CURSORS.values()) for at in steps]
        save(Path(sys.argv[1]) / "Booty-cursor-sounds-1-2-3.wav", mix(*beats, (4.9, 0, np.zeros(100))), 0.45)


main()
