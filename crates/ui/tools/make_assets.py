"""Makes crates/ui/assets, and the door's own pictures, from the fonts, the logo outline and Craig's paintings.

Run again only when one of those changes:  python3 make_assets.py <booty-next folder> <Archivo[wdth,wght].ttf>
Needs fonttools, numpy and Pillow.

Slint can drive a font's weight but not its width, so the cuts of Archivo that Booty uses are shipped as
separate fonts, each its own family. The narrow cuts also get a word space twice as wide: Archivo's own is too
tight for poster lettering.
"""
import json
import shutil
import sys
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from PIL import Image, ImageDraw

ROOT, ARCHIVO = Path(sys.argv[1]), Path(sys.argv[2])
OUT = Path(__file__).resolve().parent.parent / "assets"
DOOR = OUT.parent.parent / "door/assets"
CUTS = {
    "Poster": (62, 900, True),
    "Poster75": (75, 900, False),
    "Poster88": (88, 900, False),
    "Poster100": (100, 900, False),
    "Poster112": (112, 900, False),
    "Second": (62, 700, True),
    "Label": (75, 800, False),
    "Detail": (75, 700, False),
    "Body": (88, 600, False),
    "Wide": (125, 900, False),
}
# The logo's B inside b_outline.json: left, top, width, in the units of Craig's Photoshop file.
B_LEFT, B_TOP, B_WIDTH = 616.46, 379.64, 48.10
SCALE = 8


def fonts():
    for name, (width, weight, wide_space) in CUTS.items():
        font = instancer.instantiateVariableFont(TTFont(ARCHIVO), {"wdth": width, "wght": weight})
        if wide_space:
            space = font.getBestCmap()[ord(" ")]
            advance, bearing = font["hmtx"][space]
            font["hmtx"][space] = (advance * 2, bearing)
        family = f"Booty {name}"
        for record in list(font["name"].names):
            if record.nameID in (16, 17, 21, 22, 25):
                font["name"].removeNames(nameID=record.nameID)
        for number, text in ((1, family), (2, "Regular"), (3, f"{family}; from Archivo 2.001"), (4, family), (6, family.replace(" ", ""))):
            font["name"].setName(text, number, 3, 1, 0x409)
        # Each family has one member, so nothing is ever thickened to imitate a missing weight.
        font["OS/2"].usWeightClass, font["OS/2"].usWidthClass = 400, 5
        font["OS/2"].fsSelection = (font["OS/2"].fsSelection & ~0b100001) | 0b1000000
        font["head"].macStyle = 0
        for table in ("STAT", "DSIG"):
            if table in font:
                del font[table]
        font.save(OUT / "fonts" / f"{family.replace(' ', '')}.ttf")


def outline(name, left, top, width, out_width, height, y=0.0, which=0):
    """One named shape of the logo as a white picture whose alpha is the shape, holes included."""
    parts = [o for o in json.loads((ROOT / "design/assets/b_outline.json").read_text()) if o["name"] == name][which]["subs"]
    k = out_width / width * SCALE
    mask = Image.new("1", (out_width * SCALE, height * SCALE))
    for part in parts:
        points = []
        for a, b in zip(part, part[1:] + part[:1]):
            p0, p1, p2, p3 = a[1], a[2], b[0], b[1]
            for step in range(48):
                t = step / 48
                w = ((1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t**3)
                points.append(tuple(
                    (sum(c * p[axis] for c, p in zip(w, (p0, p1, p2, p3))) - origin) * k + shift
                    for axis, origin, shift in ((0, left, 0), (1, top, y * SCALE))
                ))
        layer = Image.new("1", mask.size)
        ImageDraw.Draw(layer).polygon(points, fill=1)
        mask = Image.frombytes("1", mask.size, bytes(x ^ y for x, y in zip(mask.tobytes(), layer.tobytes())))
    alpha = mask.convert("L").resize((out_width, height), Image.BOX)
    picture = Image.new("RGBA", alpha.size, "white")
    picture.putalpha(alpha)
    return picture


def main():
    (OUT / "fonts").mkdir(parents=True, exist_ok=True)
    (OUT / "paintings").mkdir(exist_ok=True)
    fonts()
    # The design draws the B 610 wide with 3.2 px of it above its own origin.
    outline("B", B_LEFT, B_TOP, B_WIDTH, 610, 554, y=3.2).save(OUT / "b.png", optimize=True)
    # The logo's B in its two colors, larger than the picture Craig exported: the shadow, and the letter in front of it.
    size, wide = (600, 594), 48.10 + 0.6
    b = Image.new("RGBA", size)
    for which, color in ((0, "#e833a2"), (1, "#fa9c94")):
        shape = outline("B", B_LEFT - 0.3, 375.0, wide, *size, which=which)
        b.paste(Image.new("RGBA", size, color), (0, 0), shape)
    b.save(OUT / "logo-b.png", optimize=True)
    xs = [p[0] for part in next(o for o in json.loads((ROOT / "design/assets/b_outline.json").read_text()) if o["name"] == "BOOTY")["subs"] for v in part for p in (v[1],)]
    ys = [p[1] for part in next(o for o in json.loads((ROOT / "design/assets/b_outline.json").read_text()) if o["name"] == "BOOTY")["subs"] for v in part for p in (v[1],)]
    left, right, top, bottom = min(xs), max(xs), min(ys), max(ys)
    height = round((bottom - top) / (right - left) * 152) + 2
    outline("BOOTY", left, top, right - left, 152, height, y=1).save(DOOR / "wordmark.png", optimize=True)
    # The companion app lays it over the paintings. Twice the size it has there, for screens with small pixels.
    outline("BOOTY", left, top, right - left, 304, height * 2, y=2).save(OUT / "wordmark.png", optimize=True)
    logo = Image.open(ROOT / "design/assets/booty.png")
    logo.resize((240, round(240 * logo.height / logo.width)), Image.LANCZOS).save(OUT / "booty.png", optimize=True)
    # The paintings keep their own size: several screens show a part of one at full detail.
    for system in ("naomi", "naomi2", "triforce", "chihiro", "atomiswave"):
        painting = Image.open(ROOT / f"art/originals/interface/background_{system}.jpg").convert("RGB")
        painting.save(OUT / "paintings" / f"{system}.jpg", quality=92, subsampling=0, optimize=True)
    shutil.copyfile(ROOT / "art/originals/interface/main.jpg", OUT / "paintings/arcade.jpg")
    # Geese's file has him at about four times his size. One pixel for each of his own is enough: the screen draws him larger.
    geese = Image.open(ROOT / "art/geese-laughing.webp")
    (DOOR / "geese").mkdir(exist_ok=True)
    for n in range(2):
        geese.seek(n)
        geese.convert("RGBA").resize((75, 123), Image.NEAREST).save(DOOR / "geese" / f"{n + 1}.png", optimize=True)


main()
