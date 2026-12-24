"""Makes the app's icons: the logo's B in black on yellow. python3 make_icons.py. Needs Pillow."""
import re
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
YELLOW, SHADE, INK = "#ffc800", "#d99a00", "#141014"
# The logo's B, 610 wide and 551 tall: its outline, then its two eyes. Only M, C and Z.
B = (
    "M0 81.4C0 81.4 0 300.9 0 300.9C0 444.5 102.4 498.4 184.7 498.4C236.9 498.4 287.2 471.9 302.7 415.2C310 492 "
    "385.9 550.6 464.6 550.6C537.7 550.6 610 496.6 610 380.4C610 380.4 610 194.8 610 194.8C610 139.9 583.5 106.1 "
    "529.5 94.2C529.5 94.2 101.5 0 101.5 0C38.4 -13.7 0 16.5 0 81.4Z "
    "M430.8 366.7C406.1 366.7 379.5 351.2 379.5 317.3C379.5 317.3 379.5 235 379.5 235C379.5 235 469.2 254.2 469.2 "
    "254.2C469.2 254.2 469.2 328.3 469.2 328.3C469.2 354.8 452.7 366.7 430.8 366.7Z "
    "M199.4 326.5C166.4 326.5 140.8 302.7 140.8 268.9C140.8 268.9 140.8 182 140.8 182C140.8 182 238.7 203 238.7 "
    "203C238.7 203 238.7 288.1 238.7 288.1C238.7 313.7 220.4 326.5 199.4 326.5Z "
)
WIDE, TALL, DEPTH = 610, 551, 53
# Everything is drawn at this size and made smaller.
BIG = 2048


def outlines():
    """The B's curves as points."""
    for part in re.findall(r"M[^Z]+Z", B):
        numbers = [float(n) for n in re.findall(r"-?\d+\.?\d*", part)]
        points = [(numbers[0], numbers[1])]
        for i in range(2, len(numbers), 6):
            a, b, c, d = points[-1], numbers[i:i + 2], numbers[i + 2:i + 4], numbers[i + 4:i + 6]
            for step in range(1, 41):
                t = step / 40
                u = 1 - t
                points.append(tuple(u**3 * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t**3 * d[k] for k in (0, 1)))
        yield points


def draw(letter, depth, lower=0.0):
    """The B takes this share of the width, and is this share lower than the middle. Its depth is in the B's own measure."""
    scale = letter * BIG / WIDE
    left, top = (BIG - WIDE * scale) / 2, (BIG - (TALL + depth) * scale) / 2 + lower * BIG
    field = Image.new("RGB", (BIG, BIG), YELLOW)
    for color, down in ((SHADE, depth), (INK, 0)):
        mask = Image.new("L", (BIG, BIG))
        for i, points in enumerate(outlines()):
            ImageDraw.Draw(mask).polygon([(left + x * scale, top + (y + down) * scale) for x, y in points], 0 if i else 255)
        field.paste(color, mask=mask)
    corners = Image.new("L", (BIG, BIG))
    ImageDraw.Draw(corners).rounded_rectangle((0, 0, BIG - 1, BIG - 1), BIG * 0.2245, 255)
    field.putalpha(corners)
    return field


# In the exact middle it looks too high: the eye sees the black, not its shade.
LARGE = draw(0.8, DEPTH, 0.016)
# With few pixels the B is larger and flat.
SMALL = draw(0.84, 0)


def icon(size, share=1):
    """The icon in a picture of this size, of which it takes a share."""
    picture = Image.new("RGBA", (size, size))
    wide = round(size * share)
    edge = (size - wide) // 2
    picture.paste((SMALL if size <= 32 else LARGE).resize((wide, wide), Image.LANCZOS), (edge, edge))
    return picture


# A Mac draws its icons on a grid with room around them. The others use all of it.
icon(1024, 824 / 1024).save(HERE / "booty.icns")
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
pictures = [icon(size) for size in sizes]
pictures[-1].save(HERE / "booty.ico", sizes=[(size, size) for size in sizes], append_images=pictures[:-1])
icon(512).save(HERE / "booty.png", optimize=True)
