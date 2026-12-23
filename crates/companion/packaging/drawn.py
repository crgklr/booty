"""Fails unless a picture of the screen has Booty's yellow on it: python3 drawn.py <picture.bmp>.

Says whether a packed app really draws, on test computers that have nothing but Python.
"""
import struct
import sys

YELLOW = (0xFF, 0xC8, 0x00)
# A Mac's screen changes colors a little.
NEAR = 40

data = open(sys.argv[1], "rb").read()
start, = struct.unpack_from("<I", data, 10)
width, height = struct.unpack_from("<ii", data, 18)
bits, = struct.unpack_from("<H", data, 28)
if data[:2] != b"BM" or bits not in (24, 32):
    sys.exit(f"{sys.argv[1]} is not a plain bitmap")
step, row = bits // 8, (width * bits // 8 + 3) & ~3
seen = found = 0
for y in range(0, abs(height), 4):
    for x in range(0, width, 4):
        at = start + y * row + x * step
        blue, green, red = data[at:at + 3]
        seen += 1
        found += all(abs(a - b) <= NEAR for a, b in zip((red, green, blue), YELLOW))
share = found / seen
print(f"{width}x{abs(height)}, {share:.0%} yellow")
sys.exit(share < 0.05)
