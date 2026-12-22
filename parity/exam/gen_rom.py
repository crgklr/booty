"""Cases for arcadeutils, naomi.rom, naomi.eeprom, naomi.generic_patch and naomi.rom_patch."""
import struct

from values import b

REGIONS = ["REGION_JAPAN", "REGION_USA", "REGION_EXPORT", "REGION_KOREA", "REGION_AUSTRALIA"]
FIELDS = ["version", "publisher", "names", "sequencetexts", "defaults", "date", "serial", "regions", "players",
          "frequencies", "orientations", "servicetype", "main_executable", "test_executable"]
IO = 0x8000


def raw(r, n):
    return r.randbytes(n)


def seg(r, n):
    return {"b": [{"rand": r.randrange(1, 2**32), "n": n}]}


# --- arcadeutils.binary ------------------------------------------------------------------------------------

def diff_cases(r, n):
    small = b(bytes(range(16)))
    odd = [
        [], [""], ["# comment"], ["#"], ["   # not a comment"], ["0: 00 -> 01"], ["0:00->01"], ["0: 00  ->  01 "], ["0:\t00 -> 01"],
        ["0: 00\t01 -> 02 03"], ["0x2: 02 -> FF"], ["0X2: 0x02 -> 0Xff"], ["+2: 02 -> ff"], ["-1: 0f -> ff"], ["-1: * -> ff"], ["-3: * * -> 1 2"],
        ["-20: * -> 1"], ["-20: 0 -> 1"], ["1_0: * -> 01"], ["f: 0f -> aa"], ["F: 0f 10 -> aa bb"], ["10: * -> aa"], ["10: 00 -> aa"], ["11: * -> aa"], ["100: * -> aa"],
        ["0: * -> *"], ["0: 00 -> *"], ["0: 00 01 -> 02"], ["0: -> "], ["0:->"], ["0: 00 -> 100"], ["0: 100 -> 00"], ["0: -1 -> 00"], ["0: 00 -> -1"], ["0: 05 -> 01"],
        ["0 00 -> 01"], ["0: 00 01"], ["0: 00 -> 01 -> 02"], ["zz: 00 -> 01"], ["0: zz -> 01"], [": 00 -> 01"], ["0: 00 -> 01:02"], ["0: 0 -> 1"],
        ["0: 00 -> 01", "0: 00 -> 02"], ["0: 00 -> 01", "0: 01 -> 02"], ["2: 02 03 04 -> aa bb cc", "3: 03 -> dd"], ["3: 03 -> dd", "2: 02 03 04 -> aa bb cc"],
        ["5: 05 -> 06", "1: 01 -> 02"], ["5: 05 -> 05"], ["f: 0f -> aa", "10: * -> bb"], ["10: * -> bb", "11: * -> cc"],
        ["# File size: 16", "0: 00 -> 01"], ["# File size: 17", "0: 00 -> 01"], ["#file SIZE:16", "0: 00 -> 01"], ["# File size: x", "0: 00 -> 01"],
        ["# File size: 0x10", "0: 00 -> 01"], ["# File size: 1_6", "0: 00 -> 01"], ["# File size:", "0: 00 -> 01"], ["# File size: 16 bytes", "# File size: 17"],
        ["# File size: 0", "0: * -> 1"], ["# File size: -1", "0: * -> 1"], ["##  File size: 17"], ["# File  size: 17", "0: 0 -> 1"], ["0: 00 -> 01", "# File size: 99"],
        ["# Description: Hello World "], ["#description:X", "# Description: second"], ["# DESCRIPTION: ÀÉ İ ß"], ["# Description"], ["# Description:"], ["\ufeff# Description: bom"],
        ["\u2003# x"], ["0: 00\u00a001 -> 02 03"], ["\u0661: 01 -> 02"], ["0:\u200500 -> 01"], ["0: 00 -> 01\r"], ["0: 00 -> 01\n"], ["0 : 00 -> 01"], ["1 0: * -> 1"],
        ["0: 00 -> 01 # tail"], ["0: 00 -> 01", ""], ["0: * -> 01"], ["0: ** -> 01"], ["0: 00 * 02 -> 01 02 03"],
    ]
    yield "constants", [{"op": "constants", "of": "arcadeutils.binary"}, {"op": "constants", "of": "arcadeutils.filebytes"}]
    for lines in odd:
        yield "odd", patch_steps(small, lines)
    for lines in (["0: 00 -> 01"], ["0: * -> 01"], [], ["1: * -> 0"]):
        yield "empty", patch_steps(b(b""), lines)
    sizes = [0, 1, 15, 16, 17, 1023, 1024, 1025, 2048, 3000]
    for n1, n2 in [(0, 0), (0, 1), (5, 4)] + [(s, s) for s in sizes]:
        a = raw(r, n1)
        z = bytearray(raw(r, n2)) if n1 != n2 else bytearray(a)
        if n1 == n2:
            for at in {0, n1 - 1, 1022, 1023, 1024, 1025}:
                if 0 <= at < n1:
                    z[at] ^= r.randrange(256)
        yield "diff", [{"op": "diff.diff", "a": b(a), "b": b(z)}, {"op": "fb.new", "as": "f", "data": b(a)}, {"op": "diff.diff", "a": {"h": "f"}, "b": b(z)}]
    for _ in range(n):
        size = r.choice([1, 2, 16, 40, 1030])
        a = raw(r, size)
        z = bytearray(a)
        for _ in range(r.randrange(6)):
            at = r.randrange(size)
            for k in range(at, min(size, at + r.randrange(1, 5))):
                z[k] = r.randrange(256)
        lines = []
        at_list = [i for i in range(size) if a[i] != z[i]]
        for at in at_list:
            old = "*" if r.random() < .1 else r.choice(["%02x", "%X", "%02X"]) % (a[at] if r.random() < .95 else r.randrange(256))
            lines.append(f"{at:X}: {old} -> {z[at]:02X}")
        if r.random() < .3 and lines:
            lines.append(r.choice(lines))
        if r.random() < .3:
            r.shuffle(lines)
        if r.random() < .5:
            lines.insert(0, f"# File size: {size if r.random() < .8 else size + 1}")
        if r.random() < .15:
            lines.append(f"{size + r.randrange(3):x}: * -> 7")
        yield "random", [{"op": "diff.diff", "a": b(a), "b": b(z)}, *patch_steps(b(a), lines), {"op": "diff.patch", "data": b(z), "lines": lines, "reverse": True}]
    for f in ("byteswap", "wordswap", "split16bithalves", "split8bithalves"):
        for size in range(0, 10):
            yield "swap", [{"op": "bytes." + f, "data": b(raw(r, size))}]
    for f in ("combine16bithalves", "combine8bithalves"):
        for u, lo in ((0, 0), (1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (4, 2), (2, 4), (1, 0)):
            yield "swap", [{"op": "bytes." + f, "upper": b(raw(r, u)), "lower": b(raw(r, lo))}]


def patch_steps(data, lines):
    steps = [{"op": "diff.size", "lines": lines}, {"op": "diff.description", "lines": lines}, {"op": "diff.needed_amount", "lines": lines},
             {"op": "fb.new", "as": "f", "data": data}]
    for more in ({}, {"reverse": True}, {"ignore_size_differences": True}):
        for d in (data, {"h": "f"}):
            steps.append({"op": "diff.can_patch", "data": d, "lines": lines, **more})
            steps.append({"op": "diff.patch", "data": d, "lines": lines, **more})
    return steps + [{"op": "all", "h": "f"}]


# --- arcadeutils.filebytes ---------------------------------------------------------------------------------

def file_cases(r, n):
    base = b(bytes(range(20)))
    new = {"op": "fb.new", "as": "f", "data": base}
    edges = [None, 0, 1, 5, 19, 20, 21, 100, -1, -5, -20, -21, -100]
    for start in edges:
        steps = [new]
        for stop in edges:
            for step in (None, 1, 2, -1, -3):
                steps.append({"op": "slice", "h": "f", "start": start, "stop": stop, "step": step})
        yield "slice", steps
        patched = [new, {"op": "fb.set", "h": "f", "i": 3, "value": 200}, {"op": "fb.append", "h": "f", "data": b(b"abc")}, {"op": "fb.truncate", "h": "f", "size": 22}]
        yield "slice patched", patched + steps[1:]
    for i in (0, 19, 20, -1, -20, -21, -40):
        yield "index", [new, {"op": "get", "h": "f", "i": i}, {"op": "fb.set", "h": "f", "i": i, "value": 77}, {"op": "get", "h": "f", "i": i}, {"op": "all", "h": "f"},
                        {"op": "fb.write", "h": "f"}, {"op": "fb.file", "h": "f"}]
    for v in (-1, 256):
        yield "bad value", [new, {"op": "fb.set", "h": "f", "i": 2, "value": v}, {"op": "get", "h": "f", "i": 2}, {"op": "all", "h": "f"}]
    for key, val in [((0, 0, None), b""), ((0, 0, None), b"x"), ((5, 3, None), b""), ((5, 3, None), b"x"), ((3, 5, -1), b""), ((3, 5, -1), b"x"), ((3, 5, None), b"ab"), ((3, 5, None), b"a"),
                     ((3, 5, None), b"abc"), ((3, 5, None), b""), ((None, None, 2), b"0123456789"), ((None, None, -1), bytes(range(20, 40))), ((-4, -2, None), b"zz"),
                     ((18, 30, None), b"zz"), ((18, 30, None), b"zzz"), ((25, 30, None), b"z"), ((25, 30, None), b""), ((-30, 2, None), b"zz"), ((0, 20, None), bytes(20))]:
        yield "assign", [new, {"op": "fb.setslice", "h": "f", "start": key[0], "stop": key[1], "step": key[2], "value": b(val)}, {"op": "all", "h": "f"}]
    for size in (-1, 0, 5, 19, 20, 21):
        for grow in (b"", b"xyz"):
            yield "resize", [new, {"op": "fb.append", "h": "f", "data": b(grow)}, {"op": "fb.truncate", "h": "f", "size": size}, {"op": "len", "h": "f"}, {"op": "all", "h": "f"},
                             {"op": "fb.append", "h": "f", "data": b(b"new")}, {"op": "all", "h": "f"}, {"op": "slice", "h": "f", "start": 1, "stop": None, "step": 3},
                             {"op": "fb.write_new", "h": "f"}, {"op": "fb.write", "h": "f"}, {"op": "fb.file", "h": "f"}, {"op": "all", "h": "f"},
                             {"op": "fb.set", "h": "f", "i": 0, "value": 9}, {"op": "fb.write", "h": "f"}, {"op": "fb.file", "h": "f"},
                             {"op": "fb.truncate", "h": "f", "size": 1}, {"op": "fb.write", "h": "f"}, {"op": "fb.file", "h": "f"}]
    # Copies: writing one back makes the others unusable, all the way along the family.
    family = [new, {"op": "fb.clone", "h": "f", "as": "g"}, {"op": "fb.clone", "h": "g", "as": "k"}, {"op": "fb.set", "h": "g", "i": 1, "value": 99}]
    use = [{"op": "all", "h": h} for h in "fgk"]
    each = [{"op": "len", "h": "f"}, {"op": "get", "h": "f", "i": 0}, {"op": "fb.set", "h": "f", "i": 0, "value": 1}, {"op": "fb.append", "h": "f", "data": b(b"1")},
            {"op": "fb.truncate", "h": "f", "size": 1}, {"op": "fb.add", "h": "f", "data": b(b"1"), "as": "x"}, {"op": "fb.write", "h": "f"}, {"op": "fb.write_new", "h": "f"},
            {"op": "fb.search", "h": "f", "search": b(b"\1")}, {"op": "fb.clone", "h": "f", "as": "y"}, {"op": "all", "h": "y"}]
    for h in "gk":
        yield "copies", family + use + [{"op": "fb.write", "h": h}] + use + each + [{"op": "fb.file", "h": "f"}]
    yield "copies", [new, {"op": "fb.add", "h": "f", "data": b(b"tail"), "as": "g"}, {"op": "fb.add", "h": "g", "data": {"h": "f"}, "as": "k"}, *use, {"op": "fb.append", "h": "k", "data": {"h": "g"}}, {"op": "all", "h": "k"}]
    yield "read only", [{**new, "mode": "rb"}, {"op": "fb.set", "h": "f", "i": 0, "value": 9}, {"op": "all", "h": "f"}, {"op": "fb.write_new", "h": "f"}, {"op": "fb.write", "h": "f"}, {"op": "all", "h": "f"}]
    yield "over a longer file", [new, {"op": "fb.write_new", "h": "f", "over": b(bytes(30))}, {"op": "fb.truncate", "h": "f", "size": 4}, {"op": "fb.write_new", "h": "f", "over": b(bytes(30))}]
    # Changes near a 0x8000 border: reads that cross it do not always see them.
    for size in (IO, IO + 5, 2 * IO, 3 * IO + 7):
        for at in (0, IO - 1, IO, IO + 1, 2 * IO, size - 1):
            if at >= size:
                continue
            steps = [{"op": "fb.new", "as": "f", "data": seg(r, size)}, {"op": "fb.set", "h": "f", "i": at, "value": 1}, {"op": "all", "h": "f"}]
            for lo, hi in ((IO - 16, IO + 16), (IO, 2 * IO), (IO - 1, 2 * IO + 1), (0, IO + 1), (at, at + 1), (max(0, at - 5), at + 5), (2 * IO - 4, 2 * IO + 4)):
                steps.append({"op": "slice", "h": "f", "start": lo, "stop": hi})
                steps.append({"op": "slice", "h": "f", "start": hi, "stop": lo or None, "step": -1})
            steps.append({"op": "fb.append", "h": "f", "data": b(b"0123456789")})
            steps += [{"op": "slice", "h": "f", "start": size - 16, "stop": size + 8}, {"op": "slice", "h": "f", "start": size + 8, "stop": size - 16, "step": -1}, {"op": "all", "h": "f"}]
            yield "border", steps
    # A copy shares its index of changed areas with the original.
    two = {"op": "fb.new", "as": "f", "data": seg(r, 4 * IO)}
    yield "shared index", [two, {"op": "fb.set", "h": "f", "i": 10, "value": 1}, {"op": "fb.clone", "h": "f", "as": "g"}, {"op": "fb.set", "h": "g", "i": 2 * IO + 5, "value": 2},
                           {"op": "slice", "h": "f", "start": 0, "stop": 20}, {"op": "slice", "h": "g", "start": 2 * IO, "stop": 2 * IO + 10}, {"op": "get", "h": "g", "i": 2 * IO + 5},
                           {"op": "slice", "h": "g", "start": 2 * IO, "stop": 2 * IO + 10, "step": 1}, {"op": "all", "h": "g"}]
    hay = bytes(b % 7 for b in range(300))
    for what, lo, hi in [(b"", None, None), (b"\1\2", None, None), (b"\1\2", 2, None), (b"\1\2", 298, None), (b"\1\2", 299, None), (b"\1\2", 300, None), (b"\1\2", 301, None), (b"\1\2", -1, None), (b"\1\2", 0, 2),
                         (b"\1\2", 0, 3), (b"\1\2", 5, 5), (b"\1\2", 9, 8), (b"\1\2", None, 5000), (b"\6\6", None, None), (hay, None, None), (hay + b"1", None, None), (b"", 300, None), (b"", 301, None), (b"", 302, None), (b"", 5, 4)]:
        yield "search", [{"op": "fb.new", "as": "f", "data": b(hay)}, {"op": "fb.search", "h": "f", "search": b(what), "start": lo, "end": hi}]
    yield "search for a file", [new, {"op": "fb.new", "as": "g", "data": b(bytes([4, 5]))}, {"op": "fb.search", "h": "f", "search": {"h": "g"}}]
    for size in (IO - 1, IO, 2 * IO, 2 * IO + 1):
        yield "search added part", [{"op": "fb.new", "as": "f", "data": {"b": [{"fill": 0, "n": size}]}}, {"op": "fb.append", "h": "f", "data": b(bytes(30) + b"key" + bytes(30))}, *[{"op": "fb.search", "h": "f", "search": b(b"key"), "start": at} for at in (None, 0, 5, IO - 1, size, size + 1)]]
    for at in (IO - 2, IO, 3 * IO - 2, 3 * IO, 4 * IO - 1, 5 * IO - 4, 5 * IO - 3):
        zeros = {"b": [{"fill": 0, "n": 5 * IO}]}
        for start in (0, 1, 7):
            yield "search far", [{"op": "fb.new", "as": "f", "data": zeros}, {"op": "fb.setslice", "h": "f", "start": at, "stop": at + 3, "value": b(b"key")} if at + 3 <= 5 * IO else {"op": "len", "h": "f"},
                                 {"op": "fb.search", "h": "f", "search": b(b"key"), "start": start}, {"op": "fb.search", "h": "f", "search": b(b"ke"), "start": start, "end": at + 1},
                                 {"op": "fb.write", "h": "f"}, {"op": "fb.search", "h": "f", "search": b(b"key"), "start": start}]
    for _ in range(n):
        size = r.choice([0, 1, 7, 300, IO - 3, IO, IO + 9])
        steps, names = [{"op": "fb.new", "as": "a", "data": seg(r, size)}], ["a"]
        length = {"a": size}
        for _ in range(r.randrange(3, 14)):
            h = r.choice(names)
            ln = length[h]
            where = r.randrange(ln + 2) if r.random() < .5 or ln < 40 else min(ln, max(0, r.choice([0, IO, ln]) + r.randrange(-20, 20)))
            k = r.randrange(9)
            if k == 0:
                steps.append({"op": "fb.set", "h": h, "i": where, "value": r.randrange(256)})
            elif k == 1:
                m = r.randrange(1, 9)
                steps.append({"op": "fb.setslice", "h": h, "start": where, "stop": where + m, "value": b(raw(r, m))})
            elif k == 2:
                m = r.randrange(12)
                steps.append({"op": "fb.append", "h": h, "data": b(raw(r, m))})
                length[h] += m
            elif k == 3:
                steps.append({"op": "fb.truncate", "h": h, "size": where})
                length[h] = min(ln, where)
            elif k == 4 and len(names) < 4:
                x = "abcd"[len(names)]
                steps.append({"op": "fb.clone", "h": h, "as": x})
                names.append(x)
                length[x] = ln
            elif k == 5 and r.random() < .3:
                steps += [{"op": "fb.write", "h": h}, {"op": "fb.file", "h": h}]
            elif k == 6:
                steps.append({"op": "fb.write_new", "h": h})
            else:
                steps.append({"op": "slice", "h": h, "start": where, "stop": where + r.choice([1, 5, 30, IO, IO + 40]), "step": r.choice([None, 1, 1, 2])})
                steps.append({"op": "slice", "h": h, "start": where, "stop": max(0, where - r.choice([1, 30, IO])), "step": r.choice([-1, -2])})
        yield "random", steps + [{"op": "all", "h": h} for h in names]


# --- naomi.rom ---------------------------------------------------------------------------------------------

def make_header(r=None, serial=b"BBG0", sections=((0x1000, 0x100, 0x0C021000),), entry=0x0C021000, test=None, magic=b"NAOMI           ", junk=False):
    h = bytearray(raw(r, 0x500) if junk else 0x500)
    if not junk:
        h[0x010:0x030] = b"EXAM PUBLISHER".ljust(32)
        for i in range(8):
            h[0x030 + 32 * i:0x050 + 32 * i] = f"GAME NAME {i}".encode().ljust(32)
            h[0x260 + 32 * i:0x280 + 32 * i] = (f"CREDIT TO {i}" if i < 3 else "").encode().ljust(32)
        h[0x130:0x138] = struct.pack("<HBB", 2001, 3, 9) + serial
        for i in range(5):
            h[0x1E0 + 16 * i:0x1F0 + 16 * i] = bytes([1, i % 4, i % 2, 1 + i * 6, 1, 1, 1, 0, 0, 1, 2, 3, 9, 0, 0, 0])
        h[0x428:0x42E] = bytes([7, 3, 1, 1, 0, 1])
    h[0:16] = magic
    if not junk:
        put_sections(h, 0x360, sections)
        put_sections(h, 0x3C0, test or sections[:1])
        h[0x420:0x428] = struct.pack("<II", entry, entry)
    h[0x4FF] = 0xFF
    return h


def put_sections(h, at, sections):
    for i, (off, length, load) in enumerate(sections):
        h[at + 12 * i:at + 12 * i + 12] = struct.pack("<III", off & 0xFFFFFFFF, load & 0xFFFFFFFF, length & 0xFFFFFFFF)
    if len(sections) < 8:
        h[at + 12 * len(sections):at + 12 * len(sections) + 4] = b"\xff" * 4


def read_all(h="r"):
    return [{"op": "rom.valid", "h": h}] + [{"op": "rom.get", "h": h, "field": f} for f in FIELDS]


def rom_cases(r, n):
    yield "constants", [{"op": "constants", "of": "naomi.rom"}, {"op": "constants", "of": "naomi.rom_patch"}]
    good = bytes(make_header())
    for data in (b"", b"NAOMI", good, good[:0x4FF], good[:0x500], good + b"more", good[:0x4FF] + b"\xfe", bytes(make_header(magic=b"Naomi2          ")), bytes(make_header(magic=b"NAOMI2          ")),
                 bytes(make_header(magic=b"naomi           ")), bytes(0x500), b"\xff" * 0x500):
        yield "read", [{"op": "rom.new", "as": "r", "data": b(data)}, *read_all(), {"op": "rom.data", "h": "r"}]
    yield "read file", [{"op": "fb.new", "as": "f", "data": b(good + bytes(50))}, {"op": "rom.new", "as": "r", "data": {"h": "f"}}, *read_all()]
    yield "read short file", [{"op": "fb.new", "as": "f", "data": b(good[:0x200])}, {"op": "rom.new", "as": "r", "data": {"h": "f"}}, {"op": "rom.valid", "h": "r"}, {"op": "rom.data", "h": "r"}]
    yield "default", [{"op": "rom.default", "as": "r"}, *read_all(), {"op": "rom.data", "h": "r"}, *[{"op": "rom.repr", "h": "r", "field": f} for f in ("main_executable", "test_executable", "defaults")]]

    def tweak(at, data):
        h = bytearray(good)
        h[at:at + len(data)] = data
        return [{"op": "rom.new", "as": "r", "data": b(h)}, *read_all()]
    for text in (b"\xff" * 32, b"\x80" + b"A" * 31, b"\0" * 32, b" \0 A \0 B\0 ".ljust(32, b"\0"), b"\t\n\x0b\x0c\r\x1c\x1d\x1e\x1fA\x1f\x1e\r\n\t".ljust(32), b"A" * 32, b"\x7f\x01\x02".ljust(32), b"\x85A".ljust(32)):
        for at in (0x10, 0x30, 0xB0, 0x260, 0x340):
            yield "text", tweak(at, text)
    for y, m, d in ((0, 0, 0), (1, 1, 1), (9999, 12, 31), (10000, 1, 1), (65535, 1, 1), (2001, 13, 1), (2001, 2, 29), (2000, 2, 29), (1900, 2, 29), (2001, 4, 31), (2001, 0, 31), (2001, 2, 0), (2001, 255, 255), (0, 2, 30)):
        yield "date", tweak(0x130, struct.pack("<HBB", y, m, d))
    for at in (0x428, 0x429, 0x42A, 0x42B, 0x42D):
        for v in (0, 1, 2, 3, 4, 8, 0x10, 0x1F, 0x20, 0x80, 0xFC, 0xFF):
            yield "masks", tweak(at, bytes([v]))
    for v in (0, 1, 2, 3, 7, 8, 27, 28, 29, 0x7F, 0x80, 0xFF):
        yield "defaults", tweak(0x1F0, bytes([v]) * 16)
    for secs in ([], [(0, 0, 0)], [(0xFFFFFFFE, 0xFFFFFFFF, 0xFFFFFFFF)], [(0x10, 1, 2)] * 8, [(0xFFFFFFFF, 1, 2), (1, 1, 1)], [(5, 5, 5)] * 7):
        for at in (0x360, 0x3C0):
            h = bytearray(good)
            put_sections(h, at, secs)
            yield "sections", [{"op": "rom.new", "as": "r", "data": b(h)}, *read_all()[-2:], {"op": "rom.repr", "h": "r", "field": "main_executable"}]

    def put(field, value, before=()):
        return [{"op": "rom.new", "as": "r", "data": b(good)}, *before, {"op": "rom.set", "h": "r", "field": field, "value": value}, {"op": "rom.get", "h": "r", "field": field}, {"op": "rom.data", "h": "r"}]
    names5 = [[g, f"N{i}" * 9] for i, g in enumerate(REGIONS)]
    d0 = {"region": "REGION_USA", "apply_settings": True, "force_vertical": True, "force_silent": True, "chute": "individual", "coin_setting": 28, "coin_1_rate": 255, "coin_2_rate": 0, "credit_rate": 1, "bonus": 2,
          "sequences": ["CREDIT TO 1", "", "NEW ONE", "NEW ONE", "CREDIT TO 0", "OTHER"]}
    sets = {
        "version": ["VERSION_NAOMI_1", "VERSION_NAOMI_2", 3],
        "publisher": ["", "A", "x" * 32, "y" * 40, "é", " lead", "tail ", "a\0b"],
        "names": [names5, names5[::-1], names5[:3], names5[1:], [], [[g, "é" if g == "REGION_KOREA" else "ok"] for g in REGIONS]],
        "sequencetexts": [[], ["a"], list("abcdefgh"), list("abcdefghi"), ["z" * 33], ["a", "é"], ["", "b"]],
        "date": [[2020, 12, 31], [1, 1, 1], [9999, 1, 1]],
        "serial": [b(b"BXYZ"), b(b"AXYZ"), b(b"BXY"), b(b"BXYZZ"), b(b""), b(b"B\xff\0\x80")],
        "regions": [[], REGIONS, ["REGION_KOREA", "REGION_KOREA"], ["REGION_AUSTRALIA"]],
        "players": [[], [1], [4, 2], [1, 2, 3, 4], [0], [5], [1, 1], [3, 9]],
        "frequencies": [[], [15], [31], [31, 15], [30], [15, 0]],
        "orientations": [[], ["vertical"], ["horizontal"], ["vertical", "horizontal"], ["diagonal"], ["horizontal", ""]],
        "servicetype": ["common", "individual", "Common", ""],
        "defaults": [[], [["REGION_USA", d0]], [["REGION_USA", {**d0, "force_vertical": False}]], [["REGION_JAPAN", d0]], [["REGION_USA", {**d0, "chute": "x"}]], [["REGION_USA", {**d0, "coin_setting": 256}]], [["REGION_USA", {**d0, "bonus": -1}]],
                     [["REGION_USA", {**d0, "sequences": [f"T{i}" for i in range(8)]}]], [["REGION_USA", {**d0, "sequences": ["x"] * 9}]], [["REGION_USA", {**d0, "sequences": ["é"]}]],
                     [["REGION_USA", {**d0, "sequences": ["q" * 40, "q" * 40]}]], [["REGION_USA", {**d0, "sequences": [" sp"] * 2}]], [["REGION_USA", {**d0, "sequences": [" "] * 7}]], [["REGION_USA", {**d0, "sequences": []}], ["REGION_KOREA", {**d0, "region": "REGION_KOREA", "apply_settings": False, "force_silent": False, "chute": "common"}]]],
    }
    for field, vals in sets.items():
        for v in vals:
            yield "set " + field, put(field, v)
        yield "set invalid", [{"op": "rom.new", "as": "r", "data": b(bytes(0x500))}, {"op": "rom.set", "h": "r", "field": field, "value": vals[0]}, {"op": "rom.data", "h": "r"}]
    for field in ("main_executable", "test_executable"):
        for v in ({"entrypoint": 0, "sections": []}, {"entrypoint": 0xFFFFFFFF, "sections": [[1, 2, 3]] * 8}, {"entrypoint": 1, "sections": [[1, 2, 3]] * 9}, {"entrypoint": 2**32, "sections": [[1, 2, 3]]}, {"entrypoint": -1, "sections": []},
                  {"entrypoint": 1, "sections": [[-1, 0, 0]]}, {"entrypoint": 1, "sections": [[0, 2**32, 0]]}, {"entrypoint": 5, "sections": [[0xFFFFFFFF, 1, 1], [2, 2, 2]]}):
            yield "set " + field, put(field, v)
        yield "set invalid", [{"op": "rom.default", "as": "r"}, {"op": "rom.new", "as": "r", "data": b(b"")}, {"op": "rom.set", "h": "r", "field": field, "value": {"entrypoint": 0, "sections": []}}]
    for i in range(n):
        h = make_header(r, junk=True) if i % 3 == 0 else make_header()
        if i % 3 == 1:
            for _ in range(r.randrange(1, 30)):
                h[r.randrange(0x10, 0x500)] = r.randrange(256)
        elif i % 3 == 2:
            for at in range(0x10, 0x360):
                if r.random() < .1:
                    h[at] = r.randrange(128)
            h[0x130:0x134] = struct.pack("<HBB", r.randrange(0, 11000), r.randrange(14), r.randrange(33))
        steps = [{"op": "rom.new", "as": "r", "data": b(h[:r.choice([0x500, 0x500, 0x500, 0x4FF, r.randrange(0x500)])])}, *read_all()]
        for _ in range(3):
            field = r.choice(list(sets))
            steps += [{"op": "rom.set", "h": "r", "field": field, "value": r.choice(sets[field])}, {"op": "rom.data", "h": "r"}]
        yield "random", steps + read_all()


# --- naomi.eeprom ------------------------------------------------------------------------------------------

def crc(data):
    """Only used to build inputs that reach deeper code; answers always come from the original."""
    c = 0xDEBDEB00
    for x in data + b"\0":
        c = ((c & 0xFFFFFF00) + x) & 0xFFFFFFFF
        for _ in range(8):
            c = ((c << 1) & 0xFFFFFFFF) if c < 0x80000000 else (((c << 1) & 0xFFFFFFFF) + 0x10210000) & 0xFFFFFFFF
    return struct.pack("<H", (c >> 16) & 0xFFFF)


def make_eeprom(r, serial=b"BBG0", game=None, size2=None, blank=False, system2=None):
    system = bytes([0x10]) + serial + raw(r, 11)
    system2 = system if system2 is None else system2
    head = crc(system) + system + crc(system2) + system2
    if blank:
        return head + b"\xff" * 92
    game = raw(r, r.choice([0, 1, 8, 42])) if game is None else game
    g2 = game if size2 is None else raw(r, size2)
    body = crc(game) + bytes([len(game)] * 2) + crc(g2) + bytes([len(g2)] * 2) + game + g2
    return (head + body + b"\xff" * 92)[:128]


def eeprom_cases(r, n):
    for data in (b"", b"\0", b"\xff", b"123456789", bytes(16), b"\xff" * 16, raw(r, 300)):
        yield "crc", [{"op": "ee.crc", "data": b(data)}]
    good = make_eeprom(r, game=bytes(range(10)))
    look = [{"op": "ee.serial", "h": "e"}, {"op": "ee.length", "h": "e"}, *[{"op": "ee.section", "h": "e", "section": s, "act": a} for s in ("system", "game") for a in ("name", "valid", "data")], {"op": "ee.data", "h": "e"}]
    bad = bytearray(good)
    kinds = [good, make_eeprom(r, blank=True), make_eeprom(r, game=b""), make_eeprom(r, game=bytes(42)), make_eeprom(r, game=bytes(5), size2=9), make_eeprom(r, game=bytes(43)), make_eeprom(r, game=bytes(50)), good[:127], good + b"\0", b"", bytes(128), b"\xff" * 128]
    kinds.append(make_eeprom(r, game=b"abc", system2=bytes([0x10]) + b"BXXX" + bytes(11)))
    for at in (0, 2, 3, 18, 21, 36, 38, 39, 40, 42, 43, 44, 54, 64, 127):
        bad[:] = good
        bad[at] ^= 0x41
        kinds.append(bytes(bad))
    blank1 = bytearray(make_eeprom(r, blank=True))
    for a, z in ((255, 3), (3, 255), (255, 255), (0, 255), (200, 200), (84, 0), (85, 0), (42, 255)):
        v = bytearray(blank1)
        v[38:40] = bytes([a, a])
        v[42:44] = bytes([z, z])
        v[36:38] = crc(bytes(v[44:44 + a]))
        v[40:42] = crc(bytes(v[44 + a:44 + a + z]))
        kinds.append(bytes(v))
    for data in kinds:
        yield "read", [{"op": "ee.validate", "data": b(data)}, {"op": "ee.validate", "data": b(data), "serial": b(b"BBG0")}, {"op": "ee.validate", "data": b(data), "serial": b(b"BBG")}, {"op": "ee.validate", "data": b(data), "serial": b(b"")},
                       {"op": "ee.new", "as": "e", "data": b(data)}, *look]
        yield "read file", [{"op": "fb.new", "as": "f", "data": b(data)}, {"op": "ee.validate", "data": {"h": "f"}, "serial": b(b"BBG0")}, {"op": "ee.new", "as": "e", "data": {"h": "f"}}, *look, {"op": "all", "h": "f"}]
    for serial in (b"BBG0", b"BB", b"", b"\0\xff\x80B", b"ABCDE"):
        yield "default", [{"op": "ee.default", "as": "e", "serial": b(serial)}, *look]
    base = {"region": "REGION_USA", "apply_settings": True, "force_vertical": False, "force_silent": False, "chute": "common", "coin_setting": 1, "coin_1_rate": 3, "coin_2_rate": 4, "credit_rate": 5, "bonus": 6, "sequences": ["a", "b"]}
    for more in ({}, {"apply_settings": False, "coin_setting": 9}, {"force_vertical": True}, {"force_silent": True}, {"force_vertical": True, "force_silent": True, "chute": "individual"}, {"chute": "strange"}, *[{"coin_setting": v} for v in (0, 27, 28, 29, 255, -1)],
                 {"coin_setting": 28, "bonus": 256}, {"coin_setting": 28, "bonus": 255, "credit_rate": 0}):
        yield "system defaults", [{"op": "ee.default", "as": "e", "serial": b(b"BXYZ"), "system_defaults": {**base, **more}}, *look]
    for size in (0, 1, 41, 42, 43, 46, 47, 100, 255, 256):
        yield "game defaults", [{"op": "ee.default", "as": "e", "serial": b(b"BXYZ"), "game_defaults": b(raw(r, size))}, *look]

    for kind in ("bytes", "file"):
        start = [{"op": "ee.new", "as": "e", "data": b(good)}] if kind == "bytes" else [{"op": "fb.new", "as": "f", "data": b(good)}, {"op": "ee.new", "as": "e", "data": {"h": "f"}}]
        for i in (-1, 0, 1, 2, 17, 18, 35, 36, 38, 41, 43, 44, 63, 127, 128):
            yield "bytes " + kind, start + [{"op": "get", "h": "e", "i": i}, {"op": "ee.set", "h": "e", "i": i, "value": 0x5A}, *look]
        for v in (256, -1, b(b"\7"), b(b""), b(b"ab")):
            yield "value " + kind, start + [{"op": "ee.set", "h": "e", "i": 50, "value": v}, *look, {"op": "ee.section", "h": "e", "section": "game", "act": "set", "i": 2, "value": v}, *look]
        for s0, s1, st in ((None, None, None), (0, 128, 1), (44, 54, None), (2, 18, None), (2, 19, None), (38, 40, 1), (0, 0, None), (5, 3, None), (-1, None, None), (0, -1, None), (0, 129, None), (130, None, None), (44, 48, 2), (44, 48, -1), (44, 48, 0), (120, None, None), (128, 128, None)):
            size = max(0, (128 if s1 is None else s1) - (s0 or 0))
            yield "slices " + kind, start + [{"op": "slice", "h": "e", "start": s0, "stop": s1, "step": st}, {"op": "ee.setslice", "h": "e", "start": s0, "stop": s1, "step": st, "value": b(raw(r, size))}, *look,
                                              {"op": "ee.setslice", "h": "e", "start": s0, "stop": s1, "step": st, "value": b(raw(r, size + 1))}, *look]
        for v in (-1, 0, 1, 9, 10, 11, 42, 43, 255):
            yield "length " + kind, start + [{"op": "ee.set_length", "h": "e", "value": v}, *look]
        yield "length from blank " + kind, [*(start[:-1] if kind == "bytes" else [{"op": "fb.new", "as": "f", "data": b(make_eeprom(r, blank=True))}]), {"op": "ee.new", "as": "e", "data": b(make_eeprom(r, blank=True)) if kind == "bytes" else {"h": "f"}}, *look,
                                            {"op": "ee.set_length", "h": "e", "value": 12}, *look, {"op": "ee.section", "h": "e", "section": "game", "act": "set_data", "value": b(raw(r, 12))}, *look]
        for a, z in ((5, 9), (0, 3), (3, 0), (42, 42), (20, 64)):
            yield "uneven " + kind, start + [{"op": "ee.setslice", "h": "e", "start": 38, "stop": 40, "value": b(bytes([a, a]))}, *look, {"op": "ee.setslice", "h": "e", "start": 42, "stop": 44, "value": b(bytes([z, z]))}, *look]
        for a, z in ((255, 255), (10, 255), (255, 10)):
            yield "blanking " + kind, start + [{"op": "ee.setslice", "h": "e", "start": 38, "stop": 40, "value": b(bytes([a, a]))}, {"op": "ee.setslice", "h": "e", "start": 42, "stop": 44, "value": b(bytes([z, z]))}, *look]
        yield "sizes disagree " + kind, start + [{"op": "ee.set", "h": "e", "i": 38, "value": 7}, *look, {"op": "ee.set", "h": "e", "i": 39, "value": 7}, {"op": "ee.set", "h": "e", "i": 42, "value": 7}, *look]
        for sec, size in (("system", 16), ("game", 10)):
            sc = {"op": "ee.section", "h": "e", "section": sec}
            for i in (-1, 0, size - 1, size):
                yield "section " + kind, start + [{**sc, "act": "get", "i": i}, {**sc, "act": "set", "i": i, "value": 0xA5}, {**sc, "act": "valid"}, *look]
            for s0, s1, st in ((None, None, None), (0, size, 1), (1, 3, None), (3, 1, None), (0, 0, None), (-1, None, None), (0, -1, None), (0, size + 1, None), (size + 5, None, None), (0, 4, 2)):
                m = max(0, (size if s1 is None else s1) - (s0 or 0))
                yield "section " + kind, start + [{**sc, "act": "slice", "start": s0, "stop": s1, "step": st}, {**sc, "act": "setslice", "start": s0, "stop": s1, "step": st, "value": b(raw(r, m))}, *look, {**sc, "act": "setslice", "start": s0, "stop": s1, "step": st, "value": b(b"!" * (m + 1))}, *look]
            for m in (0, size - 1, size, size + 1):
                yield "section " + kind, start + [{**sc, "act": "assign", "value": b(raw(r, m))}, *look, {**sc, "act": "set_data", "value": b(raw(r, m))}, *look]
    for _ in range(n):
        data = make_eeprom(r, raw(r, 4), size2=r.choice([None, None, 0, 3, 20]))
        steps = [{"op": "ee.validate", "data": b(data)}, {"op": "ee.new", "as": "e", "data": b(data)}] if r.random() < .5 else [{"op": "fb.new", "as": "f", "data": b(data)}, {"op": "ee.new", "as": "e", "data": {"h": "f"}}]
        for _ in range(r.randrange(1, 7)):
            k = r.randrange(5)
            if k == 0:
                steps.append({"op": "ee.set_length", "h": "e", "value": r.randrange(-1, 45)})
            elif k == 1:
                steps.append({"op": "ee.set", "h": "e", "i": r.choice([r.randrange(128), 38, 39, 42, 43]), "value": r.choice([0, 255, r.randrange(256)])})
            elif k == 2:
                steps.append({"op": "ee.section", "h": "e", "section": r.choice(["system", "game"]), "act": "set", "i": r.randrange(17), "value": r.randrange(256)})
            elif k == 3:
                steps.append({"op": "ee.section", "h": "e", "section": r.choice(["system", "game"]), "act": "set_data", "value": b(raw(r, r.choice([16, 8, 42])))})
            else:
                steps += look[-1:] if r.random() < .5 else look
        yield "random", steps + look


# --- naomi.generic_patch, naomi.rom_patch ------------------------------------------------------------------

FREE = ["4284EC310C60041E4384", "42845C311C7E0C600415", "42845C3100EB0C600415"]
QUIET = ["406312E2EC323C630943", "5923311EE36310734062"]
SRAM = 0x200000
TROJAN_AT = 234618880


def plain_rom(r, size=0x1800, **more):
    return bytearray(make_header(**more)) + bytearray(raw(r, size - 0x500))


def generic_cases(r, n):
    for both, op in ((FREE, "gp.force_freeplay"), (QUIET, "gp.force_no_attract_sound")):
        spots = [(0x1000, 0x100, 1)]
        for i, pat in enumerate(both):
            for at in (0x1000, 0x1050, 0x10F6, 0x10F7, 0x0FFF, 0x10FF):
                data = plain_rom(r, sections=spots)
                data[at:at + 10] = bytes.fromhex(pat)
                yield op, [{"op": op, "data": b(data)}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": op, "data": {"h": "f"}}, {"op": "all", "h": "f"}]
        data = plain_rom(r, sections=[(0x1000, 0x100, 1), (0x1100, 0x100, 2), (0x600, 0x100, 3)])
        for k, pat in enumerate(reversed(both)):
            data[0x1010 + k * 0x20:0x101A + k * 0x20] = bytes.fromhex(pat)
        data[0x610:0x61A] = data[0x1110:0x111A] = bytes.fromhex(both[0])
        yield op, [{"op": op, "data": b(data)}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": op, "data": {"h": "f"}}]
        for data in (b"", bytes(0x500), bytes(plain_rom(r))):
            yield op, [{"op": op, "data": b(data)}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": op, "data": {"h": "f"}}]
    base = plain_rom(r, sections=[(0x1000, 0x20, 1)])
    base[0x1000:0x1020] = bytes(range(32))
    cases = [("0102", "ff"), ("0102", "ffffff"), ("", "ff"), ("1e1f", "aabbcc"), ("1f", "aa"), ("aabb", "11"), ("0102", ""), ("", "")]
    for s, z in cases:
        yield "patch_rom", [{"op": "gp.patch_rom", "data": b(base), "search": b(bytes.fromhex(s)), "replace": b(bytes.fromhex(z))}, {"op": "fb.new", "as": "f", "data": b(base)}, {"op": "gp.patch_rom", "data": {"h": "f"}, "search": b(bytes.fromhex(s)), "replace": b(bytes.fromhex(z))}]
    for secs in ([], [(0x17F8, 0x100, 1)], [(0x17FF, 1, 1)], [(0x1800, 0x10, 1)], [(0x5000, 0x10, 1)], [(0x1000, 0, 1)], [(0x1000, 3, 1)], [(0, 0x1800, 1)], [(0x1000, 0x20, 1), (0x1010, 0x30, 2)]):
        data = plain_rom(r, sections=secs)
        data[0x17FC:0x1800] = b"\1\2\3\4"
        data[0x1012:0x1016] = b"\1\2\3\4"
        for z in (b"\xaa", b"\xaa" * 6):
            yield "patch_rom sections", [{"op": "gp.patch_rom", "data": b(data), "search": b(b"\1\2\3\4"), "replace": b(z)}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": "gp.patch_rom", "data": {"h": "f"}, "search": b(b"\1\2\3\4"), "replace": b(z)}]
    for _ in range(n):
        secs = [(r.randrange(0, 0x1900), r.randrange(0, 0x400), r.randrange(2**32)) for _ in range(r.randrange(1, 5))]
        data = plain_rom(r, sections=secs)
        for _ in range(3):
            at = r.randrange(0x500, 0x17F0)
            data[at:at + 10] = bytes.fromhex(r.choice(FREE + QUIET))
        for op in ("gp.force_freeplay", "gp.force_no_attract_sound"):
            yield "random", [{"op": op, "data": b(data)}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": op, "data": {"h": "f"}}]


def small_trojan(r, load=0x0D000000, chunk=128, size=300, date=20211213, debug=0xDDDDDDDD, at=40):
    t = bytearray(raw(r, size))
    t = bytearray(x if x not in (0xAA, 0xBB, 0xCF, 0xDD, 0xEE) else 1 for x in t)
    t[at:at + 28] = b"\xee" * 4 + struct.pack("<IIIII", 0xAAAAAAAA, load, 0xCFCFCFCF, debug, date) + b"\xee" * 4
    t[at + 40:at + 40 + chunk] = b"\xbb" * chunk
    return bytes(t)


def patch_cases(r, n):
    yield "trojan", [{"op": "rp.get_default_trojan"}, {"op": "rp.get_config", "data": {"b": [{"asset": "trojan"}]}}]
    t = small_trojan(r)
    # get_config
    for data in (t, t[:67], t[:68], t[:44], b"", b"\xee" * 4, b"\xee" * 28, b"\xee" * 100, b"\1\xee\xee", b"\0" * 60 + b"\xee" * 10, small_trojan(r, debug=0), small_trojan(r, debug=1), small_trojan(r, debug=2), small_trojan(r, date=0), small_trojan(r, date=0xFFFFFFFF), small_trojan(r, date=99), b"\xee" * 3 + t[40:], b"\xee" * 7 + t[40:]):
        for lo, hi in ((None, None), (0, None), (40, None), (41, None), (0, 0), (0, 68), (0, 67), (30, 1000), (39, 45), (200, 10)):
            yield "get_config", [{"op": "rp.get_config", "data": b(data), "start": lo, "end": hi}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": "rp.get_config", "data": {"h": "f"}, "start": lo, "end": hi}]
    for loc in (0, 5, 9, 10, 12, -2):
        for v in (b"", b"xy"):
            yield "change", [{"op": "rp.change", "data": b(bytes(10)), "value": b(v), "loc": loc}, {"op": "fb.new", "as": "f", "data": b(bytes(10))}, {"op": "rp.change", "data": {"h": "f"}, "value": b(v), "loc": loc}, {"op": "all", "h": "f"}]
    for data in (b"", b"\5\5", b"\1\5\5\5\5\2", bytes(40), b"\5" * 4):
        for sen in (5, 0, 1, 300):
            for rep in (b"", b"z", b"zz", b"zzzz"):
                yield "patch_bytesequence", [{"op": "rp.patch_bytesequence", "data": b(data), "sentinel": sen, "replacement": b(rep)}, {"op": "fb.new", "as": "f", "data": b(data)}, {"op": "rp.patch_bytesequence", "data": {"h": "f"}, "sentinel": sen, "replacement": b(rep)}]

    def both(data, step, tail=()):
        yield [{"op": "rom.new", "as": "r", "data": b(data[:0x500])}, {**step, "data": b(data)}, {**step, "data": b(data), "header": "r"}, {"op": "rom.data", "h": "r"}, *tail]
        yield [{"op": "fb.new", "as": "f", "data": b(data)}, {"op": "rom.new", "as": "r", "data": {"h": "f"}}, {**step, "data": {"h": "f"}}, {**step, "data": {"h": "f"}, "header": "r"}, {"op": "rom.data", "h": "r"}, {"op": "all", "h": "f"}, *tail]
    eight = [(0x1000 + 0x10 * i, 0x10, 0x100 * i) for i in range(8)]
    layouts = {"one": [(0x1000, 0x100, 0x0C021000)], "none": [], "seven": eight[:7], "eight": eight, "has it": [(0x1000, 0x40, SRAM)], "twice": [(0x1000, 0x40, SRAM), (0x1100, 0x40, SRAM)], "past end": [(0x17F0, 0x40, SRAM)], "far away": [(0x9000, 0x40, SRAM)], "in header": [(0x4E0, 0x40, SRAM)]}
    for name, secs in layouts.items():
        data = plain_rom(r, sections=secs)
        for size in (0x40, 0x41, 0):
            for steps in both(data, {"op": "rp.add_or_update_section", "location": SRAM, "section": b(raw(r, size)), "verbose": True}):
                yield "section " + name, steps
    for data in (b"", bytes(0x600), bytes(make_header())[:0x500], bytes(make_header())[:0x4FF]):
        for steps in both(data, {"op": "rp.add_or_update_section", "location": SRAM, "section": b(b"abcd")}):
            yield "section odd rom", steps

    for loc in (-1, 2**32):
        for steps in both(plain_rom(r), {"op": "rp.add_or_update_section", "location": loc, "section": b(b"abcd")}):
            yield "section location", steps
    chunk = raw(r, 128)
    tro = {"op": "rp.add_or_update_trojan", "trojan": b(t), "debug": 1, "options": 0, "datachunk": b(chunk), "verbose": True}
    old = small_trojan(r, date=20200101)
    L = 0x0D000000
    for name, secs in {"one": layouts["one"], "none": [], "seven": eight[:7], "eight": eight, "at end": [(0x1000, 0x100, 5), (0x1800, len(old), L)], "in middle": [(0x1000, len(old), L), (0x1300, 0x20, 6)], "no config": [(0x1200, 0x100, L)], "past end": [(0x1800, len(old) + 1, L)],
                       "eight at end": eight[:7] + [(0x1800, len(old), L)], "twice": [(0x1000, len(old), L), (0x1800, len(old), L)]}.items():
        data = plain_rom(r, sections=secs, entry=0x0C021000)
        if "end" in name or name == "twice":
            data += old
        if name in ("in middle", "twice"):
            data[0x1000:0x1000 + len(old)] = old
        variants = [{}] if name not in ("one", "at end") else [{}, {"datachunk": None}, {"datachunk": b(b"")}, {"datachunk": b(raw(r, 129))}, {"datachunk": b(raw(r, 20))}, {"debug": 0, "options": 0xFFFFFFFF}, {"debug": -1}, {"options": 2**32}, {"debug": 0xAAAAAAAA},
                                                                {"trojan": b(b"")}, {"trojan": b(raw(r, 200))}, {"trojan": b(small_trojan(r, load=0x0C021000))}, {"trojan": b(small_trojan(r, debug=1))}, {"trojan": b(small_trojan(r, chunk=100))}]
        for v in variants:
            for steps in both(data, {**tro, **v}):
                yield "trojan " + name, steps
    # The whole patcher.
    probe = [{"op": "sp." + x, "h": "p"} for x in ("has_eeprom", "eeprom_info", "get_eeprom", "has_eeprom", "has_sram", "get_sram", "has_sram", "serial", "header", "data")]
    e1, e2 = make_eeprom(r, b"BBG0", game=raw(r, 30)), make_eeprom(r, b"BBG0", blank=True)
    e3 = make_eeprom(r, b"BBG0", game=b"abc", system2=bytes([0x10]) + b"BXXX" + bytes(11))
    sram = seg(r, 0x8000)
    full = {"b": [{"asset": "trojan"}]}

    def patcher(kind, data, trojan, steps):
        head = [{"op": "sp.new", "as": "p", "rom": data, "trojan": trojan}] if kind == "bytes" else [{"op": "fb.new", "as": "f", "data": data}, {"op": "sp.new", "as": "p", "rom": {"h": "f"}, "trojan": trojan}]
        return head + steps + ([{"op": "all", "h": "f"}] if kind != "bytes" else [])
    roms = {"plain": b(plain_rom(r)), "0x8000": {"b": [{"hex": bytes(make_header()).hex()}, {"rand": 77, "n": 0x8000 - 0x500}]}, "0x7fc0": {"b": [{"hex": bytes(make_header()).hex()}, {"rand": 78, "n": 0x7FC0 - 0x500}]}, "0x18000": {"b": [{"hex": bytes(make_header()).hex()}, {"rand": 79, "n": 0x18000 - 0x500}]}}
    for kind in ("bytes", "file"):
        for name, data in roms.items():
            for tj in (b(t), full):
                put = {"op": "sp.put_eeprom", "h": "p", "eeprom": b(e1), "verbose": True}
                yield f"patcher {kind} {name}", patcher(kind, data, tj, probe + [put] + probe + [{**put, "eeprom": b(e2), "enable_debugging": True}] + probe + [{"op": "sp.put_sram", "h": "p", "sram": sram, "verbose": True}] + probe + [put] + probe + [{"op": "sp.put_sram", "h": "p", "sram": {"b": [{"fill": 3, "n": 0x8000}]}}] + probe)
                yield f"patcher {kind} {name} sram first", patcher(kind, data, tj, [{"op": "sp.put_sram", "h": "p", "sram": sram}] + probe + [put] + probe)
        for bad in (e1[:127], e1 + b"\0", b"", bytes(128), make_eeprom(r, b"BXXX"), e3):
            yield "patcher refuses", patcher(kind, roms["plain"], b(t), [{"op": "sp.put_eeprom", "h": "p", "eeprom": b(bad)}, *probe])
        for tj in (None, b(b""), {"b": [{"fill": 0, "n": 512 * 1024 + 1}]}, {"b": [{"fill": 0, "n": 512 * 1024}]}):
            yield "patcher trojan", patcher(kind, roms["plain"], tj, [{"op": "sp.put_eeprom", "h": "p", "eeprom": b(e1)}, *probe])
        for size in (0, 0x7FFF, 0x8001):
            yield "patcher sram", patcher(kind, roms["plain"], None, [{"op": "sp.put_sram", "h": "p", "sram": {"b": [{"fill": 1, "n": size}]}}, *probe])
        for data in (b(b""), b(bytes(0x600)), b(plain_rom(r, sections=[(0x1000, 0x8000, SRAM)])), b(plain_rom(r, sections=[(0x1000, 0x7FFF, SRAM)])), b(plain_rom(r, sections=eight)), b(plain_rom(r, sections=[(0x1000, 512 * 1024 + 1, 0x0C021000)])), b(plain_rom(r, sections=[(0x1000, 0, 0x0C021000)])),
                     b(plain_rom(r, sections=[(0x1000, 0x40, 0xFFFFFFF0)], entry=0xFFFFFFFF)), b(plain_rom(r, sections=[(0x1400, 0x100, 0x0C021000), (0x1500, 0x100, 0x0C021000)]))):
            yield "patcher odd rom", patcher(kind, data, b(t), probe + [{"op": "sp.put_sram", "h": "p", "sram": sram}, *probe, {"op": "sp.put_eeprom", "h": "p", "eeprom": b(e1)}, *probe])
    # Each question asked first, and a loader without settings in it.
    for data in (roms["plain"], b(plain_rom(r, sections=[(0x1000, len(t), L)], entry=L)[:0x1000] + t + bytes(200)), b(plain_rom(r, sections=[(0x1000, len(t), L)], entry=L)[:0x1000] + small_trojan(r, debug=1) + bytes(200))):
        for kind in ("bytes", "file"):
            for first in probe:
                yield "patcher first question", patcher(kind, data, b(t), [first, *probe])
    # Patch, then add settings, then send, while an earlier copy is still being read.
    whole = {"b": [{"hex": bytes(make_header()).hex()}, {"rand": 80, "n": 0x20000 - 0x500}]}
    for look_first in (False, True):
        between = [{"op": "slice", "h": "g", "start": 0x10000, "stop": 0x10020}] if look_first else []
        yield "copies in a row", [{"op": "fb.new", "as": "f", "data": whole}, {"op": "diff.patch.keep", "as": "g", "data": {"h": "f"}, "lines": ["10010: * * -> 12 34"]}, {"op": "sp.new", "as": "p", "rom": {"h": "g"}, "trojan": b(t)}, {"op": "sp.put_eeprom", "h": "p", "eeprom": b(e1)},
                                  {"op": "sp.data.keep", "as": "d", "h": "p"}, *between, {"op": "slice", "h": "d", "start": 0x360, "stop": 0x430}, {"op": "sha256", "h": "d"}, {"op": "nd.crc", "data": {"h": "d"}}, {"op": "all", "h": "d"}, {"op": "all", "h": "f"}]
    # Settings that lie across a 0x8000 border of the file.
    for pad in (0x7F00, 0x7F40, 0x7F54, 0x7F80, 0x7FA8, 0x7FC0, 0x7FD8, 0x7FFF):
        data = {"b": [{"hex": bytes(make_header()).hex()}, {"rand": pad, "n": pad - 0x500}]}
        for kind in ("bytes", "file"):
            yield f"border {kind}", patcher(kind, data, b(t), [{"op": "sp.put_eeprom", "h": "p", "eeprom": b(e1)}, *probe, {"op": "sp.put_eeprom", "h": "p", "eeprom": b(e2)}, *probe])
    for _ in range(n):
        tj = small_trojan(r, load=r.choice([L, 0x0C021000, r.randrange(2**32)]), size=r.randrange(240, 600), at=r.randrange(0, 60), date=r.randrange(2**32))
        secs = [(r.randrange(0x500, 0x1900), r.randrange(0x200), r.choice([L, SRAM, 0x0C021000, r.randrange(2**32)])) for _ in range(r.randrange(9))]
        data = plain_rom(r, sections=secs, entry=r.choice([0x0C021000, L, r.randrange(2**32)]))
        steps = []
        for _ in range(3):
            k = r.randrange(3)
            steps += [{"op": "sp.put_eeprom", "h": "p", "eeprom": b(make_eeprom(r)), "enable_debugging": r.random() < .5}] if k else [{"op": "sp.put_sram", "h": "p", "sram": seg(r, 0x8000)}]
            steps += probe
        yield "random", patcher(r.choice(["bytes", "file"]), b(data), b(tj), steps)
    # Last, so that the numbers of the cases above stay: the borders of the section the game starts in.
    mine = small_trojan(r, debug=1)
    for kind in ("bytes", "file"):
        for entry in (L - 1, L, L + len(mine) - 1, L + len(mine), L + len(mine) + 1):
            data = plain_rom(r, sections=[(0x1000, len(mine), L)], entry=entry)[:0x1000] + mine + bytes(200)
            yield "entry border", patcher(kind, b(data), b(t), [*probe, {"op": "sp.put_eeprom", "h": "p", "eeprom": b(e1)}, *probe])
        for size in (512 * 1024 - 1, 512 * 1024, 512 * 1024 + 1):
            head = plain_rom(r, sections=[(0x1000, size, L)], entry=L)[:0x1000]
            data = {"b": [{"hex": bytes(head + mine).hex()}, {"fill": 1, "n": size - len(mine)}]}
            yield "largest section", patcher(kind, data, b(t), probe)


SUITES = {"arcadeutils.binary": (diff_cases, 60), "arcadeutils.filebytes": (file_cases, 120), "naomi.rom": (rom_cases, 90), "naomi.eeprom": (eeprom_cases, 120),
          "naomi.generic_patch": (generic_cases, 40), "naomi.rom_patch": (patch_cases, 50)}

