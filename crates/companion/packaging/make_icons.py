"""Makes the app's icons from the logo's B: python3 make_icons.py. Needs Pillow. Run again only when the B changes."""
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
B = Image.open(HERE.parents[1] / "ui/assets/logo-b.png").convert("RGBA")
YELLOW = "#ffc800"


def icon(size, field, corner, letter):
    """The B on a yellow field. All three are shares of the icon: the field's width, its corner, the B's width."""
    big = size * 4
    picture = Image.new("RGBA", (big, big))
    edge = round(big * (1 - field) / 2)
    ImageDraw.Draw(picture).rounded_rectangle((edge, edge, big - edge - 1, big - edge - 1), round(big * corner), YELLOW)
    wide = round(big * letter)
    b = B.resize((wide, round(wide * B.height / B.width)), Image.LANCZOS)
    picture.alpha_composite(b, ((big - b.width) // 2, (big - b.height) // 2 + round(big * 0.01)))
    return picture.resize((size, size), Image.BOX)


# A Mac draws its icons on a grid with room around them. The others use all of it, and small ones need a larger B.
icon(1024, 824 / 1024, 185 / 1024, 0.54).save(HERE / "booty.icns")
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
pictures = [icon(size, 1, 0, 0.8 if size < 48 else 0.68) for size in sizes]
pictures[-1].save(HERE / "booty.ico", sizes=[(size, size) for size in sizes], append_images=pictures[:-1])
icon(512, 1, 0, 0.68).save(HERE / "booty.png", optimize=True)
