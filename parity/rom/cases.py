"""Inputs for the judge: every edge the source branches on, its own tests, real files, and seeded random ones.

A group is a generator of requests that never ends; the judge takes as many as it was asked for. Edges come first.
Inputs may be built with the source's own code. Expected answers are never made here.
"""
import base64, copy, glob, itertools, json, os, random, struct

import naomi
from naomi import NaomiEEPRom, NaomiExecutable, NaomiRom, NaomiRomRegionEnum, NaomiRomSection, NaomiSettingsPatcher
from naomi.settings import NaomiSettingsManager, get_default_settings_directory
from settings.settings import SettingsConfig

ROOT = os.environ["PARITY_SOURCE"]
ROMS = os.environ.get("BOOTY_TEST_ROMS", "/roms")
CRC_BYTES = [0, 1, 18, 19, 36, 37, 40, 41]
PATTERNS = {
    "force_freeplay": ["4284ec310c60041e4384", "42845c311c7e0c600415", "42845c3100eb0c600415"],
    "force_no_attract_sound": ["406312e2ec323c630943", "5923311ee36310734062"],
}


def patch_files():
    out = {}
    for path in sorted(glob.glob(f"{ROOT}/patches/*")):
        with open(path) as f: out[os.path.basename(path)] = [l.strip() for l in f if l.strip()]
    return out


def definitions():
    out = {}
    for path in sorted(glob.glob(get_default_settings_directory() + "/*.settings")):
        with open(path) as f: out[os.path.basename(path)] = f.read()
    return out


class Make:
    def __init__(self, seed): self.r = random.Random(seed)

    def some(self, *options): return self.r.choice(options)
    def chance(self, p): return self.r.random() < p
    def bytes(self, n): return self.r.randbytes(n)
    def few(self, top): return self.r.randint(0, top)

    # ---- reordering bytes

    def util(self):
        for fn in ("byteswap", "wordswap", "split16bithalves", "split8bithalves"):
            for n in range(10): yield {"op": "util", "fn": fn, "a": self.bytes(n).hex()}
        for fn in ("combine16bithalves", "combine8bithalves"):
            for a, b in itertools.product(range(6), repeat=2): yield {"op": "util", "fn": fn, "a": self.bytes(a).hex(), "b": self.bytes(b).hex()}
        while True:
            yield {"op": "util", "fn": self.some("byteswap", "wordswap", "split16bithalves", "split8bithalves", "combine16bithalves", "combine8bithalves"),
                   "a": self.bytes(self.few(300)).hex(), "b": self.bytes(self.few(300)).hex()}

    # ---- patch files

    ODD_LINES = [
        "0: 00 -> 01", "0: * -> 01", "0: 00 -> *", "0: -> ", "0: 00 -> 01 02", "0: 00 01 -> 02", "0:00->01", "0 00 -> 01", "0: 00 01", "0: 00 -> 01 -> 02",
        "zz: 00 -> 01", "0: zz -> 01", "0: 100 -> 01", "0: 00 -> 100", "0: 00 -> -1", "0: -1 -> 1", "-1: 00 -> 01", "-1: * -> 01", "-4: * -> 01", "-4: 00 -> 01",
        "-100: 00 -> 01", "-100: * -> 01", "8: 00 -> 01", "8: * -> 01", "9: 00 -> 01", "9: * -> 01", "FFFFFFFFFFFF: 00 -> 01", "0: 0x0 -> 0x1", "0: 0_0 -> 0_1", "0:\t00\t->\t01",
        "0: 00\t01 -> 02\t03", " # 0: 1 -> 2", "#", "# File size: 8", "# file size: 9", "#File Size:8", "# File size: eight", "# File size: 0x8", "# File size:", "# File size: 1_0",
        "# Description: Hello THERE ", "#description:", "# DESCRIPTION:\tx", "0: ٠ -> ١", "0: 00 -> 01\n", "", " ", ":", "->", ":->", "+0: +0 -> +1", "0: 00 * -> 01 02", "0x0: 00 -> 01",
        "0: 00 -> 01 #c", "# Description: ÀÉß İ", "# File size: -8", "# File size: 8.0",
        "# File size: ८", "0: * * -> 1 2", "7: 0 0 -> 1 2", "7: * * -> 1 2", "7: * * * -> 1 2 3",
    ]

    def diff(self):
        def every(lines, image, **more):
            for file, fn in itertools.product((False, True), ("patch", "can_patch")):
                for reverse, ignore in itertools.product((False, True), repeat=2):
                    yield {"op": "diff", "fn": fn, "lines": lines, "file": file, "reverse": reverse, "ignore": ignore, "image": image, **more}
        zeros = {"hex": "00" * 8}
        for line in self.ODD_LINES:
            for fn in ("size", "description", "needed_amount"): yield {"op": "diff", "fn": fn, "lines": [line]}
            yield from every([line], zeros)
            yield from every(["# File size: 8", line, "2: 0 -> 5", "1: 00 -> 4"], zeros)
        for lines in ([], ["1: 0 -> 5", "1: 0 -> 6"], ["1: 0 -> 5", "1: 5 -> 6"], ["-3: * -> 5", "1: 0 -> 6"], ["-1: * -> 5", "2: 0 -> 6"], ["3: 0 -> 1", "2: 0 -> 1", "-8: 0 -> 7"]):
            yield {"op": "diff", "fn": "needed_amount", "lines": lines}
            yield from every(lines, zeros)
        for lines in patch_files().values():
            for fn in ("size", "description", "needed_amount"): yield {"op": "diff", "fn": fn, "lines": lines}
        for file in (False, True):
            for a, b in ((b"", b""), (b"a", b""), (b"a", b"b"), (bytes(3000), bytes(3000)), (bytes(1024), bytes(1023) + b"x"), (bytes(2050), b"x" * 2050), (b"\x0f\xf0", b"\xff\x00")):
                yield {"op": "diff", "fn": "diff", "file": file, "image": {"hex": a.hex()}, "other": {"hex": b.hex()}}
        while True:
            n = self.some(1, 8, 40, 1500, 3000)
            data = bytearray(self.bytes(n))
            other, lines = bytearray(data), []
            for _ in range(self.few(6)):
                at, k = self.r.randrange(n), self.r.randint(1, 9)
                new = self.bytes(len(data[at:at + k]))
                other[at:at + k] = new
            if self.chance(0.3):
                yield {"op": "diff", "fn": "diff", "file": self.chance(0.5), "image": {"hex": data.hex()}, "other": {"hex": other.hex()}}
            from arcadeutils import BinaryDiff
            lines = BinaryDiff.diff(bytes(data), bytes(other))
            for _ in range(self.few(2)):
                how = self.few(7)
                if how == 0: lines.insert(self.few(len(lines)), self.some(*self.ODD_LINES))
                elif how == 1: lines = [l.replace("->", self.some("=>", "->->", " -> ")) for l in lines]
                elif how == 2: lines = [l.lower() for l in lines]
                elif how == 3 and lines:
                    i = self.r.randrange(len(lines)); w = lines[i].split(" "); j = self.r.randrange(len(w)); w[j] = self.some("*", "00", "FF", "", "g", "1FF"); lines[i] = " ".join(w)
                elif how == 4: data = data[:self.few(n)]
                elif how == 5: self.r.shuffle(lines)
                elif how == 6: lines = lines + lines
                else: lines.append(f"{self.r.randrange(n + 3):X}: * -> {self.few(255):02X}")
            image = {"hex": data.hex()}
            file = self.chance(0.5)
            if file and self.chance(0.4): image["before"] = [["append", 0, self.bytes(self.few(9)).hex()], ["truncate", 0, self.few(n + 5)]]
            yield {"op": "diff", "fn": self.some("patch", "patch", "can_patch"), "lines": lines, "file": file, "reverse": self.chance(0.3), "ignore": self.chance(0.3), "image": image}

    # ---- files with changes laid over them

    def file_bytes(self):
        block = 0x8000
        fixed = {
            "a change in the last block of a longer read": [["set_at", 0, block, 7], ["slice", 0, block - 1, block + 1, None], ["slice", 0, block, block + 2, None], ["slice", 0, block + 1, block - 2, -1], ["search", 0, "07", block - 4, None]],
            "clones share their block index": [["set_at", 0, 1, 7], ["clone", 0], ["slice", 0, 0, 9, None], ["set_at", 1, 2 * block, 8], ["slice", 1, 0, 9, None], ["slice", 0, 0, 9, None], ["set_at", 0, block + 5, 9], ["slice", 0, block, block + 9, None], ["slice", 1, 2 * block, 2 * block + 9, None], ["slice", 1, block, block + 9, None], ["slice", 1, None, None, None]],
            "written back": [["clone", 0], ["clone", 1], ["append", 0, "0102"], ["write_back", 0], ["len", 0], ["len", 1], ["slice", 1, 0, 1, None], ["at", 1, 0], ["set_at", 1, 0, 1], ["set_slice", 1, 0, 1, None, "00"], ["append", 1, "00"], ["truncate", 1, 0], ["plus", 1, "00"], ["search", 1, "00", None, None], ["write_to", 1, ""], ["write_back", 1], ["clone", 1], ["len", 3], ["slice", 3, -4, None, None], ["append", 0, "03"], ["write_back", 0], ["handle", 0]],
            "cut and written back twice": [["truncate", 0, 5], ["set_at", 0, 1, 1], ["write_back", 0], ["handle", 0], ["set_at", 0, 2, 2], ["write_back", 0], ["handle", 0], ["truncate", 0, 3], ["append", 0, "aa"], ["write_back", 0], ["handle", 0]],
            "edges": [["at", 0, -1], ["at", 0, -(3 * block)], ["at", 0, -(3 * block + 1)], ["at", 0, 3 * block], ["at", 0, 3 * block - 1], ["set_at", 0, 3 * block, 0], ["set_at", 0, -(3 * block + 5), 1], ["slice", 0, None, None, 0], ["slice", 0, 3, 3, 0], ["slice", 0, -(4 * block), None, None], ["slice", 0, None, -(4 * block), None], ["slice", 0, None, None, -1], ["slice", 0, None, -(4 * block), -1], ["slice", 0, None, None, -7000], ["slice", 0, 5, -(4 * block), -2], ["slice", 0, None, None, 9999], ["slice", 0, 9, 3, None], ["slice", 0, 3, 9, -1], ["set_slice", 0, 3, 3, None, ""], ["set_slice", 0, 3, 3, None, "00"], ["set_slice", 0, 9, 3, None, "00"], ["set_slice", 0, 9, 3, None, ""], ["set_slice", 0, 3, 9, -1, "00"], ["set_slice", 0, 3, 9, -1, ""], ["set_slice", 0, 3, 5, None, "00"], ["set_slice", 0, 3, 5, None, "000000"], ["set_slice", 0, 3, 5, None, ""], ["set_slice", 0, 3, 5, 0, "00"], ["set_slice", 0, 3, 3, 0, "00"], ["set_slice", 0, 3, 3, 0, ""], ["truncate", 0, -1], ["search", 0, "", None, None], ["search", 0, "", 5, 2], ["search", 0, "", 3 * block, None], ["search", 0, "", 3 * block + 1, None], ["search", 0, "", 3 * block + 2, None], ["search", 0, "00", -1, None], ["search", 0, "0000", 3 * block - 1, None], ["search", 0, "00", 5, 5], ["search", 0, "00", 5, 9999999], ["search_image", 0, 0], ["truncate", 1, 3], ["search_image", 0, 0], ["search", 0, "ff" * 9, None, None], ["write_back", 0]],
            "a longer file than its clone": [["clone", 0], ["truncate", 1, 40], ["search_image", 0, 1], ["search_image", 1, 0], ["truncate", 0, 100], ["append", 0, "ab" * 50], ["slice", 0, 90, 120, None], ["slice", 0, 90, 120, 3], ["slice", 0, 120, 90, -1], ["slice", 0, 149, 101, -1], ["slice", 0, 140, 145, None], ["slice", 0, 95, 100, None], ["at", 0, 101], ["append_image", 0, 0], ["plus_image", 0, 0], ["write_to", 0, "ff" * 300], ["write_back", 0], ["handle", 0]],
        }
        for steps in fixed.values(): yield {"op": "file_bytes", "image": {"hex": bytes(3 * block).hex()}, "steps": steps}
        yield {"op": "file_bytes", "image": {"hex": bytes(3 * block + 77).hex()}, "steps": [["search", 0, "ff", None, None], ["search", 0, "00ff", 50, None], ["set_at", 0, 3 * block + 70, 255], ["search", 0, "00ff", 50, None]]}
        # The first read stops at the end of the file, missing what was added after it, so the search has to go back for more.
        for size in (block, block + 9, 2 * block - 10, 2 * block):
            for start in (None, 5, size - 30): yield {"op": "file_bytes", "image": {"hex": bytes(size).hex()}, "steps": [["append", 0, "00" * 40 + "ff" + "00" * 9], ["search", 0, "00ff", start, None], ["search", 0, "ff01", start, None]]}
        for steps in fixed.values(): yield {"op": "file_bytes", "image": {"hex": bytes(range(8)).hex()}, "steps": steps}
        yield {"op": "file_bytes", "image": {"hex": ""}, "steps": [["len", 0], ["slice", 0, None, None, None], ["slice", 0, None, None, -1], ["at", 0, 0], ["at", 0, -1], ["search", 0, "00", None, None], ["search", 0, "", None, None], ["append", 0, ""], ["append", 0, "01"], ["at", 0, 0], ["write_back", 0], ["handle", 0]]}
        while True:
            n = self.some(3, 50, 600, block - 2, block + 3, 2 * block, 3 * block + 77)
            data = bytearray(self.bytes(16) * (n // 16 + 1))[:n]

            def place():
                if self.chance(0.1): return None
                edge = self.some(0, 0, n, block, 2 * block, n // 2, -n, -1, -block)
                return edge + self.some(0, 0, 1, -1, 2, -2, self.few(40), -self.few(40))
            steps = []
            for _ in range(self.r.randint(3, 25)):
                i, name = self.few(3), self.r.choices(["clone", "append", "append_image", "plus", "plus_image", "truncate", "len", "at", "slice", "set_at", "set_slice", "search", "write_to", "write_back", "handle"], [2, 3, .3, .5, .3, 2, 1, 4, 10, 6, 6, 4, 1, .5, .5])[0]
                step = [name, i]
                if name in ("append", "plus"): step.append(self.bytes(self.few(60) if self.chance(0.9) else 40000).hex())
                elif name.endswith("_image"): step.append(self.few(3))
                elif name == "truncate": step.append(place() or 0)
                elif name == "at": step.append(place() or 0)
                elif name == "slice": step += [place(), place(), self.some(None, None, 1, -1, 2, -3, 700)]
                elif name == "set_at": step += [place() or 0, self.few(255)]
                elif name == "set_slice":
                    a, k = place(), self.few(20)
                    s = self.some(None, None, None, 1, -1, 2)
                    b = place() if self.chance(0.2) else (a or 0) + k * (s or 1)
                    step += [a, b, s, self.bytes(k if self.chance(0.9) else self.few(20)).hex()]
                elif name == "search":
                    at = self.few(n - 1)
                    step += [(bytes(data[at:at + self.few(12)]) if self.chance(0.8) else self.bytes(2)).hex(), place(), place()]
                elif name == "write_to": step.append(self.bytes(self.some(0, 9)).hex())
                steps.append(step)
            for i in range(4): steps.append(["slice", i, None, None, None])
            yield {"op": "file_bytes", "image": {"hex": data.hex()}, "steps": steps}

    # ---- headers

    GETS = ["valid", "version", "publisher", "names", "sequencetexts", "defaults", "date", "serial", "regions", "players", "frequencies", "orientations", "servicetype", "main_executable", "test_executable"]

    def text(self, top=40):
        return "".join(self.some("A", "b", " ", "\0", "'", '"', "\t", "7", "é" if self.chance(0.02) else "x", "\\") for _ in range(self.few(top)))

    def eeprom_defaults(self, region, valid=0.95):
        texts = ["", "ONE", "CREDIT TO START", "TWO", self.text(20), "3", "4", "5", "6", "7", "8"]
        return [region, self.chance(0.7), self.chance(0.5), self.chance(0.5), self.some("individual", "common") if self.chance(valid) else "both"] + \
            [self.some(0, 1, 27, 28, 29, self.few(255))] + [self.few(255) for _ in range(4)] + [[self.some(*texts) for _ in range(self.some(0, 3, 8, 8, 8 if self.chance(valid) else 9))]]

    def executable(self, top=9):
        n = self.few(top)
        return [self.r.getrandbits(32), [[self.some(0, 0x1000, 0xFFFFFFFF if self.chance(0.1) else 1, self.r.getrandbits(32)), self.r.getrandbits(self.some(8, 32)), self.r.getrandbits(32)] for _ in range(n)]]

    def header_step(self):
        if self.chance(0.4): return [self.some(*self.GETS)]
        r, name = self.r, self.some("version", "publisher", "names", "sequencetexts", "defaults", "date", "serial", "regions", "players", "frequencies", "orientations", "servicetype", "main_executable", "test_executable")
        pick = lambda *o: [self.some(*o) for _ in range(self.few(5))]
        value = {
            "version": lambda: self.some(1, 2), "publisher": self.text, "names": lambda: [[i, self.text()] for i in range(5) if self.chance(0.97)],
            "sequencetexts": lambda: [self.text() for _ in range(self.some(0, 3, 8, 8, 9))],
            "defaults": lambda: [[i if self.chance(0.97) else (i + 1) % 5, self.eeprom_defaults(i)] for i in r.sample(range(5), self.few(5))],
            "date": lambda: [self.some(1998, 2001, 0, 9999, 10000, 65535), self.some(0, 1, 2, 12, 13), self.some(0, 1, 28, 29, 30, 31, 32)],
            "serial": lambda: self.some(b"BBG0", b"ABC0", b"B", b"", b"BABCD", b"B\0\xff ").hex(), "regions": lambda: pick(0, 1, 2, 3, 4),
            "players": lambda: pick(1, 2, 3, 4, 1, 2, 3, 4, 0, 5, -1), "frequencies": lambda: pick(15, 31, 15, 31, 24), "orientations": lambda: pick("horizontal", "vertical", "vertical", "sideways"),
            "servicetype": lambda: self.some("individual", "common", "none"), "main_executable": self.executable, "test_executable": self.executable,
        }[name]()
        return ["set_" + name, value]

    def header_bytes(self):
        """A header with something in every field, sometimes damaged."""
        h = bytearray(NaomiRom.default().data)
        if self.chance(0.3): h[:16] = b"Naomi2          "
        for at in range(0x10, 0x130, 0x20): h[at:at + 0x20] = self.some(b"SOME GAME", b"\0TITLE\0 ", b"\x1cX\x1f").ljust(0x20, self.some(b" ", b"\0"))
        h[0x130:0x134] = struct.pack("<HBB", self.some(0, 2001, 1998, 12000), self.few(13), self.few(32))
        h[0x134:0x138] = self.some(b"BBG0", b"ABC0", b"BAC0")
        h[0x1E0:0x230] = bytes(self.some(0, 1, 2, 3, 28, self.few(255)) for _ in range(0x50))
        for i, at in enumerate(range(0x260, 0x360, 0x20)): h[at:at + 0x20] = (b"TEXT %d" % i if self.chance(0.7) else b"").ljust(0x20)
        for at in (0x360, 0x3C0):
            for i in range(self.few(8)): h[at + 12 * i:at + 12 * i + 12] = struct.pack("<III", self.few(1 << 20), self.r.getrandbits(32), self.few(1 << 20))
            if i < 7 and self.chance(0.7): h[at + 12 * i + 12:at + 12 * i + 16] = b"\xff" * 4
        for at in (0x428, 0x429, 0x42A, 0x42B, 0x42D): h[at] = self.some(0, 1, 2, 3, 0x1F, self.few(255))
        if self.chance(0.15): h[self.some(0, 5, 0x4FF)] = 0x41
        if self.chance(0.1): h[self.r.randrange(0x10, 0x360)] = 0x80 | self.few(127)
        return bytes(h)

    def header(self):
        yield {"op": "header", "default": True, "steps": [[g] for g in self.GETS]}
        full = [["set_sequencetexts", [str(i) for i in range(8)]], ["set_defaults", [[0, [0, True, True, True, "common", 1, 1, 1, 1, 1, ["new"]]]]], ["set_defaults", [[1, [1, True, False, True, "individual", 1, 1, 1, 1, 1, ["7", "0", ""]]]]], ["defaults"]]
        yield {"op": "header", "default": True, "steps": full}
        yield {"op": "header", "default": True, "steps": [["set_defaults", [[0, [0, True, True, True, "common", 1, 1, 1, 1, 1, [""] * 9]]]], ["set_defaults", [[0, [0, True, True, True, "common", 1, 1, 1, 1, 1, ["né"]]]]], ["set_names", [[0, "x"], [1, "é"]]], ["set_names", [[0, "y"]]], ["set_sequencetexts", ["a", "é", "b"]], ["set_publisher", "x" * 50], ["set_publisher", "é"], ["names"], ["publisher"]]}
        for i in range(256): yield {"op": "header", "image": {"hex": (NaomiRom.default().data[:0x428] + bytes([i] * 6) + NaomiRom.default().data[0x42E:]).hex()}, "steps": [[g] for g in ("regions", "players", "frequencies", "orientations", "servicetype")]}
        for n in (0, 1, 0x4FF, 0x500, 0x501): yield {"op": "header", "file": self.chance(0.5), "image": {"hex": (NaomiRom.default().data + b"x")[:n].hex()}, "steps": [["valid"], ["version"]]}
        bad = b"\0" + NaomiRom.default().data[1:]
        yield {"op": "header", "image": {"hex": bad.hex()}, "steps": [[g] for g in self.GETS]}
        good = {"version": 1, "publisher": "", "names": [], "sequencetexts": [], "defaults": [], "date": [2000, 1, 1], "serial": "", "regions": [], "players": [], "frequencies": [], "orientations": [], "servicetype": "", "main_executable": [0, []], "test_executable": [0, []]}
        yield {"op": "header", "image": {"hex": bad.hex()}, "steps": [["set_" + k, v] for k, v in good.items()]}
        for path in sorted(glob.glob(ROMS + "/*")):
            with open(path, "rb") as f: data = f.read(0x600)
            yield {"op": "header", "file": True, "image": {"hex": data.hex()}, "steps": [[g] for g in self.GETS]}
        while True:
            yield {"op": "header", "file": self.chance(0.3), "image": {"hex": self.header_bytes().hex()}, "steps": [self.header_step() for _ in range(self.r.randint(1, 12))] + [[g] for g in self.GETS]}

    # ---- EEPROMs

    def eeprom_bytes(self, serial=b"BBG0"):
        n = self.some(None, 0, 1, 16, 17, 42, self.few(42))
        e = bytearray(NaomiEEPRom.default(serial, game_defaults=None if n is None else self.bytes(n)).data)
        if self.chance(0.5):
            e[2] = self.few(255); e[8:18] = self.bytes(10); e[20:36] = e[2:18]
            e[0:2] = e[18:20] = NaomiEEPRom.crc(bytes(e[2:18]))
        return bytes(e)

    def eeprom(self):
        for n in range(0, 40): yield {"op": "eeprom", "fn": "crc", "data": self.bytes(n).hex()}
        good, blank = NaomiEEPRom.default(b"BBG0", game_defaults=bytes(17)).data, NaomiEEPRom.default(b"BBG0").data
        for file in (False, True):
            for i in range(128):
                bad = bytearray(good); bad[i] ^= 1
                yield {"op": "eeprom", "fn": "validate", "data": bad.hex(), "file": file}
            for data in (good, blank, good[:127], good + b"\0", b""):
                for serial in (None, "42424730", "41414141"): yield {"op": "eeprom", "fn": "validate", "data": data.hex(), "serial": serial, "file": file}
                yield {"op": "eeprom", "fn": "open", "data": data.hex(), "file": file, "steps": [["length"], ["serial"], ["part", 0], ["part", 1]]}
            crc_edges = [["set", i, 0] for i in CRC_BYTES + [-1, 128, 127]] + [["set_slice", i, i + 1, None, "00"] for i in range(128)]
            yield {"op": "eeprom", "fn": "open", "data": good.hex(), "file": file, "steps": crc_edges}
            for first, second in itertools.product((0xFF, 0, 5, 200), repeat=2):
                steps = [["set_slice", 38, 40, None, bytes([first] * 2).hex()], ["set_slice", 42, 44, None, bytes([second] * 2).hex()], ["data"], ["length"], ["game"], ["part", 1], ["part", 2], ["part_get", 2, 190], ["part_get", 2, 80]]
                yield {"op": "eeprom", "fn": "open", "data": good.hex(), "file": file, "steps": steps}
            for at in (39, 43): yield {"op": "eeprom", "fn": "open", "data": good.hex(), "file": file, "steps": [["set", at, 9], ["data"], ["length"], ["set_length", 3], ["data"], ["part", 1]]}
            # A length that runs off the end: the source accepts it, and stops at its own check when a write would not fit.
            for length in (60, 200):
                far = [["set_slice", 38, 40, None, bytes([length] * 2).hex()], ["set_slice", 42, 44, None, bytes([length] * 2).hex()], ["data"], ["length"], ["game"], ["part", 2]]
                for last in (["part_set", 2, length - 1, 5], ["part_set", 2, 0, 5], ["part_set_slice", 2, length - 3, length, None, "010203"], ["part_set_slice", 2, 0, 3, None, "010203"], ["set_game", "07" * length]):
                    yield {"op": "eeprom", "fn": "open", "data": good.hex(), "file": file, "steps": far + [last]}
            yield {"op": "eeprom", "fn": "open", "data": good.hex(), "file": file, "steps": [["get", -1], ["get", 128], ["get", 127], ["set", -1, 0]]}
            for n in (-1, 0, 1, 42, 43): yield {"op": "eeprom", "fn": "open", "data": blank.hex(), "file": file, "steps": [["set_length", n], ["length"], ["game"], ["part", 2], ["part", 1], ["data"]]}
            args = [(None, None, None), (0, 3, None), (0, 3, 1), (0, 3, 2), (-1, 3, None), (0, -1, None), (5, 2, None), (0, 500, None), (500, None, None), (3, 3, None), (-1, 500, 2), (0, 500, 2)]
            steps = [[k] + p + list(a) for a in args for k, p in (("slice", []), ("part_slice", [0]), ("part_slice", [1]))]
            steps += [["set_slice", *a, "000102"] for a in args] + [["part_set_slice", i, *a, v] for a in args for i in (0, 1) for v in ("000102", "")]
            steps += [["set_slice", 44, None, None, "11" * 84], ["set_slice", None, 2, None, "0000"]]
            steps += [[k, i, at] + v for i in (0, 1) for at in (-1, 0, 15, 16, 17) for k, v in (("part_get", []), ("part_set", [7]))]
            yield {"op": "eeprom", "fn": "open", "data": good.hex(), "file": file, "steps": steps}
        for n in (0, 3, 4, 5): yield {"op": "eeprom", "fn": "default", "serial": self.bytes(n).hex(), "steps": []}
        for n in (0, 1, 41, 42, 43, 200, 255, 256): yield {"op": "eeprom", "fn": "default", "serial": "42424730", "game": self.bytes(n).hex(), "steps": [["length"]]}
        while True:
            if self.chance(0.35):
                system = self.eeprom_defaults(self.few(4)) if self.chance(0.8) else None
                yield {"op": "eeprom", "fn": "default", "serial": self.bytes(4).hex(), "system": system, "game": None if self.chance(0.3) else self.bytes(self.few(43)).hex(), "steps": [["length"], ["serial"], ["part", 1]]}
                continue
            data = bytearray(self.eeprom_bytes())
            if self.chance(0.1): data[self.few(127)] ^= 1 << self.few(7)
            steps = []
            for _ in range(self.few(12)):
                a = self.some(None, 0, self.few(130)); k = self.few(8)
                n = self.some(0, 1, 16, 17, self.few(43))
                steps.append(self.some(
                    ["data"], ["length"], ["serial"], ["set_length", n], ["system"], ["game"], ["set_system", self.bytes(16 if self.chance(0.9) else 3).hex()], ["set_game", self.bytes(n).hex()],
                    ["get", self.few(130)], ["slice", a, self.few(130), None], ["set", self.few(129), self.few(255)], ["set_slice", a, (a or 0) + k, None, self.bytes(k).hex()], ["part", self.few(5)],
                    ["part_set_data", self.few(5), self.bytes(n).hex()], ["part_get", self.few(5), self.few(20)], ["part_slice", self.few(5), a, self.few(20), None], ["part_set", self.few(5), self.few(20), self.few(255)],
                    ["part_set_slice", self.few(5), a, (a or 0) + k, None, self.bytes(k).hex()]))
            yield {"op": "eeprom", "fn": "open", "data": data.hex(), "file": self.chance(0.4), "steps": steps}

    # ---- whole games, small

    def game(self, size=None, serial=None, sections=None, entry=None):
        """A small game that loads a piece or two of itself."""
        size = size or self.some(0x500, 0x700, 0x1800, 0x7FFE, 0x9000)
        data = bytearray(self.bytes(64) * (size // 64 + 1))[:size]
        rom = NaomiRom(NaomiRom.default().data)
        if sections is None:
            sections = []
            for _ in range(self.some(1, 1, 2, 3, 7, 8)):
                at = self.few(size)
                length = self.few(size - at + (50 if self.chance(0.1) else 0))
                sections.append([at, length, self.some(0x0C021000, 0x0D000000, 0x200000 if self.chance(0.1) else 0x8C020000)])
        rom.main_executable = NaomiExecutable(entry or self.some(0x0C021000, 0x0D000500), [NaomiRomSection(*s) for s in sections])
        data[:0x500] = rom.data
        data[0x134:0x138] = serial or self.some(b"BBG0", b"BAC0", b"BZZ9")
        return data

    def generic(self):
        for fn, patterns in PATTERNS.items():
            for file in (False, True):
                for p in map(bytes.fromhex, patterns):
                    for at in (0x500, 0x700 - 10, 0x700 - 9, 0x600):
                        data = self.game(0x700, sections=[[0x500, 0x100, 1], [0x600, 0x100, 2]])
                        data[at:at + 10] = p
                        yield {"op": "generic", "fn": fn, "file": file, "image": {"hex": data[:0x700].hex()}}
                for sections in ([], [[0, 5, 1]], [[0x500, 0xFFFF, 1]], [[0x9000, 9, 1]], [[0x500, 0, 1]]):
                    data = self.game(0x700, sections=sections)
                    yield {"op": "generic", "fn": fn, "file": file, "image": {"hex": data.hex()}}
                    data[0x600:0x60A] = bytes.fromhex(patterns[0])
                    yield {"op": "generic", "fn": fn, "file": file, "image": {"hex": data.hex()}}
                    data[0] = 0
                    yield {"op": "generic", "fn": fn, "file": file, "image": {"hex": data.hex()}}
        while True:
            fn, data = self.some(*PATTERNS), self.game()
            for _ in range(self.few(3)):
                # Past the header: in the section table it would make a section of gigabytes, which the source walks one byte at a time.
                at = self.r.randint(0x428, len(data))
                data[at:at + 10] = bytes.fromhex(self.some(*PATTERNS[fn]))[:len(data) - at]
            file = self.chance(0.5)
            image = {"hex": data.hex()}
            if file and self.chance(0.4): image["before"] = [["append", 0, (self.bytes(30) + bytes.fromhex(self.some(*PATTERNS[fn])) + self.bytes(9)).hex()], ["set_slice", 0, 0x500, 0x50A, None, self.some(*PATTERNS[fn])]] if len(data) > 0x510 else []
            yield {"op": "generic", "fn": fn, "file": file, "image": image}

    @staticmethod
    def trojan(location=0x0DFC0000, debug=0xDDDDDDDD, date=20210501, room=128, size=600, entry=0xAAAAAAAA):
        """A stand-in for the real trojan with the same blanks."""
        mark = b"\xEE" * 4
        body = b"\x09\x00" * 20 + mark + struct.pack("<IIIII", entry, location, 0xCFCFCFCF, debug, date) + mark + b"\x01" * 8 + b"\xBB" * room
        return body.ljust(size, b"\x02")

    def patcher(self):
        T = self.trojan
        for file in (False, True):
            hexed = lambda b, **k: {"file": file, "image": {"hex": bytes(b).hex()}, **k}
            mark = b"\xEE" * 4
            for data in (T(), T(debug=0), T(debug=1), T(debug=2), b"", mark, mark * 7, mark * 6 + b"\0", T()[:60], T()[:67], T()[:68], mark + bytes(20) + mark, b"\0" + mark + bytes(20) + mark, T(debug=5) + T(), mark + bytes(24), mark + bytes(20) + b"\xEE\xEE", b"\xEE" * 3, b"\xEE" * 100):
                for start, end in ((None, None), (0, 0), (3, None), (40, 68), (40, 67), (41, None), (0, 9999), (9999, 99999), (5, 3), (-68, None), (-3, None), (-900, 40), (3, -5)):
                    yield {"op": "patcher", "fn": "get_config", **hexed(data, start=start, end=end)}
            for at in (0, 3, 9, 10, 11, 50, -1, -2, -9, -10, -11, -50):
                for new in ("", "0102", "01" * 20): yield {"op": "patcher", "fn": "change", **hexed(bytes(range(10)), at=at, bytes=new)}
            # Settings are looked for at every one of these places. Some have a change inside or beside them.
            for change in ([], [0x7FF0, "EE" * 28], [0x8060, "00"], [0x8100, T(debug=0)[40:68].hex()], [0x17FFE, "EEEEEEEE"]):
                before = {"before": [["set_slice", 0, change[0], change[0] + len(change[1]) // 2, None, change[1]]]} if change and file else {}
                for end in (0x18100, 0x8200, 0x811C, 0x8118, 0x8104, 0x8103):
                    yield {"op": "patcher", "fn": "get_config", "file": file, "image": {"hex": (bytes(0x7F20) + b"\xEE" * 0x120 + b"\xEE\xEE\xEE\xEE\0" * 60 + bytes(0x18000)).hex(), **before}, "start": 0x7F00, "end": end}
            for data in (b"", bytes(700), b"\xAA" * 9 + b"\1", b"\1\xAA\xAA\2\xAA\xAA\xAA\xAA"):
                for sentinel in (0, 1, 0xAA):
                    for new in ("", "05", "01020304"): yield {"op": "patcher", "fn": "patch_bytesequence", **hexed(data, sentinel=sentinel, bytes=new)}
            for location, section, more in ((0x200000, [32768, "0102"], {}), (0x0C021000, "0102", {}), (0x0C021000, [0x80, "07"], {}), (5, "", {}), (0x0C021000, "", {})):
                for sections in ([[0x500, 0x80, 0x0C021000]], [[0x500, 0x80, 0x0C021000]] + [[0, 1, i] for i in range(7)], [], [[0x8000, 0x80, 0x0C021000]], [[0x500, 0, 0x0C021000]], [[0x9000, 0, 0x0C021000]]):
                    data = self.game(0x700, sections=sections)
                    for head in (None, self.game(0x500)[:0x500].hex()):
                        yield {"op": "patcher", "fn": "add_or_update_section", **hexed(data, location=location, section=section, header=head)}
            for made in (T(), T()[:20], T(room=20), b"", T(entry=1), T(location=0x0C021000)):
                for sections in ([[0x500, 0x80, 0x0C021000]], [[0x500, 0x80, 0x0C021000]] + [[0, 1, i] for i in range(7)], []):
                    for chunk in ("", "33" * 128):
                        yield {"op": "patcher", "fn": "add_or_update_trojan", **hexed(self.game(0x700, sections=sections), trojan=[len(made), made.hex() or "00"], debug=1, options=3, chunk=chunk, header=self.some(None, self.game(0x500)[:0x500].hex()))}
            for n in (NaomiSettingsPatcher.MAX_TROJAN_SIZE, NaomiSettingsPatcher.MAX_TROJAN_SIZE + 1): yield {"op": "patcher", "fn": "steps", "trojan": [n, "00"], "steps": [["has_eeprom"]], **hexed(self.game(0x500))}
            e, other = NaomiEEPRom.default(b"BBG0", game_defaults=bytes(17)).data, bytearray(NaomiEEPRom.default(b"BBG0").data)
            other[21:25] = b"BAC0"; other[18:20] = NaomiEEPRom.crc(bytes(other[20:36]))
            looks = [["has_eeprom"], ["eeprom_info"], ["get_eeprom"], ["has_eeprom"], ["has_sram"], ["get_sram"], ["has_sram"], ["serial"], ["rom"], ["data"]]
            for trojan in ("default", None, [0, "00"]):
                for put in (e, bytes(other), e[:127], bytes(128), NaomiEEPRom.default(b"BAC0").data):
                    yield {"op": "patcher", "fn": "steps", "trojan": trojan, "steps": [["put_eeprom", put.hex(), False]] + looks, **hexed(self.game(0x900, serial=b"BBG0"))}
            for debug, extra in itertools.product((False, True), ([], [["put_sram", [32768, "01"]]])):
                yield {"op": "patcher", "fn": "steps", "trojan": "default", "steps": [["put_eeprom", e.hex(), debug], *extra, ["put_eeprom", NaomiEEPRom.default(b"BBG0", game_defaults=bytes([4] * 17)).data.hex(), not debug, True]] + looks + [["put_sram", [32768, "0203"], None, True]] + looks, **hexed(self.game(0x900, serial=b"BBG0", sections=[[0x500, 0x80, 0x0C021000]]))}
            yield {"op": "patcher", "fn": "steps", "steps": [["put_sram", [5, "00"]], ["has_sram"], ["rom_set_serial", "42424242"], ["serial"], ["data"]], **hexed(self.game(0x900))}
            full = self.game(0x900, serial=b"BBG0", sections=[[0x500, 0x80, i] for i in range(8)])
            yield {"op": "patcher", "fn": "steps", "trojan": "default", "steps": [["put_sram", [32768, "00"]], ["has_sram"], ["get_sram"], ["has_sram"], ["put_eeprom", e.hex(), False]] + looks, **hexed(full)}
            broken = self.game(0x900); broken[0] = 0
            yield {"op": "patcher", "fn": "steps", "trojan": "default", "steps": [["put_eeprom", e.hex(), False], ["put_eeprom", "00", False], ["put_sram", [32768, "00"]], ["put_sram", "00"], ["has_sram"], ["get_sram"], ["has_eeprom"], ["eeprom_info"], ["get_eeprom"], ["serial"], ["rom"], ["data"]], **hexed(broken)}
            twice = {"trojan": [600, T().hex()], "debug": 0, "options": 0}
            attached = self.game(0x900, sections=[[0x500, 0x100, 0x0C021000], [0x600, 0x300, 0x0DFC0000]])
            attached[0x600:0x900] = T(size=0x300, entry=7)
            for chunk in ("", "44" * 128): yield {"op": "patcher", "fn": "add_or_update_trojan", **twice, "chunk": chunk, **hexed(attached)}
            no_eeprom = self.game(0x900, entry=0x0DFC0010, sections=[[0x500, 0x100, 0x0C021000], [0x600, 0x300, 0x0DFC0000]])
            no_eeprom[0x600:0x900] = T(size=0x300)
            yield {"op": "patcher", "fn": "steps", "steps": looks, **hexed(no_eeprom)}
            with_sram = self.game(0x8700, sections=[[0x600, 1, 0x0C021000], [0x700, 32768, 0x200000]])
            for steps in (looks, [["has_sram"], ["get_sram"], ["has_sram"]]): yield {"op": "patcher", "fn": "steps", "steps": steps, **hexed(with_sram)}
            large = self.game(0x900, serial=b"BBG0", entry=0x0C021000, sections=[[0x500, NaomiSettingsPatcher.MAX_TROJAN_SIZE + 1, 0x0C021000], [0x500, 0x200, 0x0C021000]])
            for at in (None, 0x520):
                data = bytearray(large)
                if at: data[at:at + 68] = T()[:68]
                yield {"op": "patcher", "fn": "steps", "steps": looks, **hexed(data)}
        while True:
            file, serial = self.chance(0.6), self.some(b"BBG0", b"BAC0")
            data = self.game(self.some(0x700, 0x1800, 0x7FF0, 0x8000), serial=serial, sections=None if self.chance(0.4) else [[0x500, 0x100, 0x0C021000]])
            image = {"hex": data.hex()}
            if file and self.chance(0.3): image["before"] = [["append", 0, self.bytes(self.few(99)).hex()], ["set_slice", 0, 0x500, 0x504, None, "01020304"]]
            made = T(size=self.some(300, 600, 40000), room=self.some(128, 128, 200, 90), debug=self.some(0xDDDDDDDD, 0xDDDDDDDD, 7), location=self.some(0x0DFC0000, 0x0DFC0000, 0x0C021000))
            if self.chance(0.2): made = self.bytes(self.few(40)) + made
            trojan = self.some("default", [len(made), made.hex()], [len(made), made.hex()])
            if self.chance(0.2):
                yield {"op": "patcher", "fn": "add_or_update_trojan", "file": file, "image": image, "trojan": trojan, "debug": self.few(1), "options": self.few(9), "chunk": self.some("", self.bytes(128).hex(), self.bytes(8).hex())}
                continue
            steps = []
            for _ in range(self.r.randint(1, 7)):
                e = bytearray(self.eeprom_bytes(serial))
                if self.chance(0.1): e[self.few(127)] ^= 1
                steps.append(self.some(["put_eeprom", e.hex(), self.chance(0.3), self.chance(0.3)], ["put_eeprom", e.hex(), False, False], ["put_sram", [32768, self.bytes(3).hex()], None, self.chance(0.3)], ["has_eeprom"], ["eeprom_info"], ["get_eeprom"], ["has_sram"], ["get_sram"], ["data"], ["rom_set_serial", self.some(b"BBG0", b"BAC0", b"B123").hex()] if self.chance(0.2) else ["serial"]))
            yield {"op": "patcher", "fn": "steps", "file": file, "image": image, "trojan": trojan, "steps": steps + [["get_eeprom"], ["get_sram"], ["rom"], ["data"]]}
