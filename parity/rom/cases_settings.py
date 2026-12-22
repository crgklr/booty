"""Inputs for the settings half: definition files, JSON, the manager and the editor's rules."""
import copy, itertools, json, os, unicodedata, unittest

import limits
import settings.settings as S
import source
from cases import Make as Images, definitions, patch_files
from naomi import NaomiEEPRom, NaomiRom
from naomi.settings import NaomiSettingsManager

SCRATCH = os.environ.get("PARITY_SCRATCH", "/tmp")


def from_source_tests():
    """Every call the source's own tests make, with its arguments, plus the definition texts they use."""
    calls, texts, skipped = [], [], []

    def spy(cls, name, make):
        real = cls.__dict__[name]
        fn = real.__func__ if isinstance(real, staticmethod) else real.fget if isinstance(real, property) else real

        def call(*a, **k):
            try: calls.append(make(*a, **k))
            except Exception as e: skipped.append(f"{cls.__name__}.{name}: {e!r}")
            return fn(*a, **k)
        setattr(cls, name, staticmethod(call) if isinstance(real, staticmethod) else property(call) if isinstance(real, property) else call)
        return cls, name, real
    ds = lambda all_: [source.d_setting(s) for s in all_]
    whole = lambda fn: lambda s: {"op": "state", "fn": fn, "filename": s.filename, "settings": ds(s.settings), "kind": s.type, "big_endian": s.endian == ">"}
    undo = [
        spy(S.ReadOnlyCondition, "evaluate", lambda cond, settings: {"op": "state", "fn": "read_only", "condition": source.d_ro(cond), "settings": ds(settings)}),
        spy(S.DefaultConditionGroup, "evaluate", lambda cond, settings: {"op": "state", "fn": "default", "condition": source.d_group(cond), "settings": ds(settings)}),
        spy(S.SettingsConfig, "defaults", lambda c: {"op": "state", "fn": "defaults", "filename": c.filename, "settings": ds(c.settings)}),
        spy(S.Settings, "to_bytes", whole("to_bytes")), spy(S.Settings, "length", whole("length")),
        spy(S.Settings, "from_config", lambda config, data, type=None, big_endian=False: {"op": "state", "fn": "from_config", "filename": config.filename, "settings": ds(config.settings), "data": bytes(data).hex(), "kind": type, "big_endian": big_endian}),
        spy(S.SettingsConfig, "from_data", lambda filename, data: texts.append((filename, data)) or {"op": "config", "filename": filename, "text": data}),
        spy(S.Setting, "from_json", lambda filename, jsondict, context: {"op": "setting_json", "filename": filename, "json": source.enc(jsondict), "context": list(context)}),
    ]
    try:
        suite = unittest.defaultTestLoader.loadTestsFromName("tests.test_settings")
        result = unittest.TextTestRunner(stream=open(os.devnull, "w")).run(suite)
    finally:
        for cls, name, real in undo: setattr(cls, name, real)
    if not result.wasSuccessful() or result.testsRun < 10: raise SystemExit(f"the source's own tests did not run: {result}")
    if skipped: raise SystemExit(f"calls in the source's own tests that were not understood: {skipped[:3]}")
    return calls, texts


class Make(Images):
    WORDS = ["Sound", "Region", "Event", "Voice Type", "A", "b", "B", "Read-Only Mode", "x\\, y", "c\\:d", "plus\\+one", "1+1", "a-b", "é", "Coin 1B", "two  words", "\\-", "Unknown"]

    # ---- definition files

    ODD_BITS = [
        "", " ", "byte", "2 bytes", "4 bytes", "3 bytes", "0 bytes", "-1 bytes", "x bytes", "1_0 bytes", " 1  bytes", "half-byte", "nibble", "1 nibble", "2 half-bytes", "2 nibbles", "by te", "1 abyte", "2 xnibbles", "1 byte or nibble", "٤ bytes",
        "read-only", "read only", "read-only if A is 1", "read-only unless A is 1 or 2", "read-only if A", "read-only if A is", "read-only if A is x", "read-only if A is 1 or", "not read-only", "aread-only unless A is 1", "read-only if A is 1 is 2", "read-only if  A  is  0 1 ",
        "default is 0", "default is 1", "default is 12", "default is 12 34", "default is 12 34 56 78", "default is 1234567", "default is", "default is ", "default", "default is x", "default is -1", "default is +1", "default is 0x", "default is 1 23", "a default is 0", "default is 0 if A is 1", "default is 0 unless A is 1", "default is 0 if A", "default is 0 if A is x", "default is 5 if A is 1 or 2",
        "default is value of A", "default is value of A + 1", "default is value of A - 1", "default is value of A - 1F", "default is value of A + 1 - 2", "default is value of A+x", "default is value of A-x", "default is value of a-b + 1", "default is value of A if A is 1", "default is value of A + 2 if A is 1 or FF", "default is value of A if b is 1", "default is value of A unless A is 1", "default is the value of A", "default is value of plus\\+one", "default is value of  ", "default is value of A +", "default is value of A - ",
        "display before A", "display after A", "display", "display near A", "xdisplay before A", "display after", "display before A before b", "display before nobody", "display after x\\, y",
        "values are 1 to 5", "value is 5", "values are 1 to 5 in hex", "value is 0F in hex", "values are 5 to 1", "values are 1-2 to 3", "values are A to 1 0", "0 - Off", "1 - On", "0 1 - Spaced", "0-", "-", "- x", "x - y", "x", "1 to", " to 1", "1 to x", "0x10 - Hex", "0 - a - b", "0 - a\\, b", "0 - a\\: b", "0 - \\é", "0 - \\", "0 - \\\\", "0 - __ESCAPED__", "0 - __ESCAPED__QQ==__", "0 - __ESCAPED__Q__", "0 - __ESCAPED__/w==__", "0 - __ESCAPED__é__", "0 - __ESCAPED__QQ=__", "0 - __ESCAPED__Q*Q=*=x__", "0 - __ESCAPED__QUJD__", "0 - __ESCAPED__QUJDR__", "0 - __ESCAPED____", "1", "FF", "100", "values are 0 to FF", "value is 1_0", "value is ١", "in hex", "5 in hex in hex", "10 in hex", "values are value is 3",
        "read-only if __ESCAPED__A is 1", "default is 0 if __ESCAPED__A is 1", "default is value of __ESCAPED__A", "0 - __ESCAPED__A", "0 - \\a\\b\\,", "0 to 1FFFFF", "0 - \x1c", "0 -\x85x", "\x1f0 - x", "0 - İ",
    ]

    def odd_files(self):
        yield from ["", "\n\n", "# only\n # comments", "byte", " 0 - x\nA: byte", "A", "A:", "A: ", ":", ": byte, read-only", "A\\:B", "A\\:B: byte, read-only", "A:\n byte\n read-only", "A: byte,\n 0 - x", "A:byte\r\n0 - x\r1 - y\x0b2 - z\x0c3 - w\x1c4 - a\x1d5 - b\x1e6 - c\x857 - d\u20288 - e\u20299 - f\x1fA - g",
                    "A: byte: 0 - x", "A: byte, 0 - x\nA: byte, 1 - y", "A: nibble, read-only", "A: nibble, read-only\nB: byte, read-only", "A: nibble, read-only\nB: nibble, read-only\nC: byte, read-only", "A: byte, read-only, display after B\nB: byte, read-only, display after A", "A: byte, read-only, display after B\nB: byte, read-only, display before C\nC: byte, read-only",
                    "A: nibble, read-only, display after C\nC: byte, read-only", "A: byte, read-only, display after A", "A: nibble, read-only, display after C\nB: nibble, read-only\nC: byte, read-only", "a: byte, read-only, display after b\nc: byte, read-only", "__ESCAPED__x: byte", "__ESCAPED__QQ==__: byte, read-only", "__ESCAPED__Q__: byte, read-only", "\ufeffA: byte, read-only",
                    "A: byte, values are 0 to FF\nB: 4 bytes, read-only, default is value of A", "A: 2 bytes, values are 0 to F\nB: 2 bytes, read-only, default is value of A + 1", "A: 4 bytes, read-only, default is value of B if B is 1 or 2\nB: 4 bytes, value is 1", "A: byte, read-only, default is value of A", "A: byte, read-only, default is 1 if B is 2, default is 3 if C is 4\nB: byte, read-only\nC: byte, read-only",
                    "A: byte, read-only, default is 1 if q is 2, default is 3 if r is 4, default is 3 if s is 4, default is 3 if s is 5", "A: byte, read-only, default is 1 if q is 2", "A: 99999999999999999999 bytes, value is 1", "A: 99999999999999999999 bytes, value is 1 in hex", "A: byte, value is " + "F" * 33, "A: byte, value is " + "F" * 31, "A: 513 bytes, value is 1 in hex"]
        for bit in self.ODD_BITS:
            # Two bytes that copy another setting have 65,536 rules, which takes seconds: enough to do that a few times.
            slow = "value of" in bit and bit not in ("default is value of A - 1F", "default is value of A + 2 if A is 1 or FF")
            for before in ("", "byte, ", "nibble, ", *([] if slow else ["2 bytes, "]), "4 bytes, ", "3 bytes, "):
                yield f"A: {before}{bit}\nb: byte, 0 - x"
            yield f"A: byte, read-only, {bit}, {bit}\nb: byte, read-only, default is 2"
            yield f"b: byte, 0 - x, default is 0\nA: byte, 0 - y, default is 1, {bit}"
            yield f"b: byte, 0 - x, default is 0\nA: byte, 0 - y, default is 1 if b is 0, {bit}"
        for n in range(5):
            for hidden in itertools.product("QR=*", repeat=n): yield f"A: byte, 0 - __ESCAPED__{''.join(hidden)}__, read-only"
        for a, b in itertools.product(("0", "1", "0 if b is 1", "value of b", "value of b if b is 0"), repeat=2):
            yield f"b: byte, 0 - x\nA: byte, read-only, default is {a}, default is {b}"

    def definition(self):
        """A file that mostly makes sense."""
        lines, names = [], []
        for _ in range(self.r.randint(1, 9)):
            name = self.some(*self.WORDS) + self.some("", "", " " + str(self.few(9)))
            pair = self.chance(0.25)
            for half in range(2 if pair else 1):
                bits = ["half-byte" if pair else self.some("byte", "byte", "1 byte", "2 bytes", "4 bytes")]
                other = self.some(*names) if names else "A"
                v = lambda: f"{self.few(15 if pair else 255):X}"
                if self.chance(0.5): bits.append("default is " + v())
                elif self.chance(0.5): bits += [f"default is {v()} if {other} is 0", f"default is {v()} unless {other} is {self.some('0', '0 or 1')}"]
                elif self.chance(0.4) and (bits[0] != "2 bytes" or self.chance(0.05)): bits.append(f"default is value of {other}" + self.some("", " + 1", " - 2", " if " + other + " is 0 or 1"))
                if self.chance(0.3): bits.append("read-only")
                else:
                    if self.chance(0.3): bits.append(f"read-only {self.some('if', 'unless')} {other} is {v()}")
                    if self.chance(0.4): bits.append(f"values are {v()} to {v()}" + self.some("", " in hex"))
                    bits += [f"{i:x} - {self.some('Off', 'On', 'x', 'Level')}{self.few(3)}" for i in range(self.r.randint(1, 4))]
                if self.chance(0.1): bits.append(f"display {self.some('before', 'after')} {other}")
                if self.chance(0.05): self.r.shuffle(bits)
                label = name + (" low" if half else "")
                lines.append(label + ":" + self.some(" ", "") + (", " if self.chance(0.6) else "\n  ").join(bits))
                names.append(label)
        if self.chance(0.12): lines.pop(self.r.randrange(len(lines)))
        return "\n".join(lines)

    def damaged(self, text):
        for _ in range(self.few(3)):
            at = self.few(len(text))
            how = self.few(3)
            if how == 0: text = text[:at] + self.some(",", ":", "\n", " ", "-", "\\", "is", "\0", "é", "#", " if ", " to ", *self.ODD_BITS) + text[at:]
            elif how == 1: text = text[:at] + text[at + self.few(6):]
            elif how == 2:
                lines = text.split("\n"); self.r.shuffle(lines); text = "\n".join(lines)
            else: text = text.replace(self.some(*text) if text else " ", self.some("", " ", "0"), 2)
        return text

    def reads(self, text):
        """Data to read with a definition, mostly of the right length."""
        if limits.beyond({"text": text}): return []
        try:
            config = S.SettingsConfig.from_data("x", text)
            n = S.Settings("x", config.settings).length
        except Exception: n = self.few(9)
        out = []
        for _ in range(2):
            data = self.bytes(n if self.chance(0.9) else self.few(n + 3))
            if self.chance(0.5): data = bytes(self.few(4) for _ in data)
            out.append({"data": data.hex(), "edits": [[self.few(99), self.some(None, {"i": str(self.some(0, 1, 2, 15, 255, 256, 70000, -1, 1 << 32))}, {"i": str(self.few(5))})] for _ in range(self.few(4))]})
        return out

    def saved(self, text, name, kind):
        """JSON for these settings, sometimes wrong."""
        if limits.beyond({"text": text}): return None
        try:
            config = S.SettingsConfig.from_data(name, text)
            made = S.Settings(name, config.settings, type=kind)
            for s in made.settings: s.current = self.some(None, self.few(9))
            out = made.to_json()
        except Exception: return None
        return source.enc(self.spoil(out) if self.chance(0.5) else out)

    ODD_VALUES = [None, True, False, 0, 1, -1, 7, 2.5, 1e16, -1.5e-7, 1e22, 123456789.125, float("inf"), float("nan"), 1e39, 1 << 100, "", "0", "12", " 7 ", "x", "0x1", "1.0", "BYTE", "NIBBLE", "UNKNOWN", "it's", "a\"b'c", "tab\t\x00\x7f é \u200b 😀 \U000e0001 \xad", [], ["1"], [1, 2.9, "3", True], [None], ["x"], [[1]], [float("inf")], [float("nan")], {}, {"1": "a"}, {"x": "y"}, {"1": None, "01": 5, "2": [1, {"k": 1.0}]}, {"name": "A"}, {"name": "A", "values": [1], "negate": True}, {"name": "A", "values": [1], "negate": 1}, {"name": "A", "values": 1, "negate": True}, {"name": "A", "values": ["x"], "negate": True}, {"name": 1, "values": [], "negate": True},
                  [{"name": "A", "values": ["1"], "negate": False, "default": "5"}], [{"name": "A", "values": [1], "negate": False, "default": True}], [{"name": "A", "values": [1], "negate": False}], [{"name": "A", "values": [1], "negate": False, "default": "x"}], [{"name": "A", "values": ["x"], "negate": False, "default": 1}], [{"name": "A", "values": None}], [{"name": None}], [{"name": "A", "values": [], "negate": None}], [{}], [5]]

    def spoil(self, value):
        """Changes one thing somewhere inside."""
        value = copy.deepcopy(value)
        spots, todo = [], [value]
        while todo:
            v = todo.pop()
            for k in (list(v) if isinstance(v, dict) else range(len(v)) if isinstance(v, list) else []):
                spots.append((v, k)); todo.append(v[k])
        for v, k in self.r.sample(spots, min(len(spots), self.some(1, 1, 2))):
            if isinstance(v, dict) and self.chance(0.2): v.pop(k, None)
            elif not (isinstance(v, list) and k >= len(v)): v[k] = copy.deepcopy(self.some(*self.ODD_VALUES))
        return value

    def config(self):
        calls, texts = from_source_tests()
        yield from (c for c in calls if c["op"] == "config")
        real = [(n, t) for n, t in definitions().items()]
        readme = open(os.environ["PARITY_SOURCE"] + "/naomi/settings/definitions/README.md").read()
        real += [("README", block) for block in readme.split("```")[1::2]]
        yield {"op": "config", "filename": "", "blank": True, "reads": [{"data": ""}, {"data": "00"}], "json": source.enc({"settings": [], "filename": None}), "kind": None}
        yield {"op": "config", "filename": "", "blank": True, "json": source.enc({"settings": [], "filename": "x"}), "kind": "game", "context": ["here"]}
        for name, text in texts + real + [("odd.settings", t) for t in self.odd_files()]:
            for kind in (None, "game"):
                yield {"op": "config", "filename": name, "text": text, "kind": kind, "big_endian": self.chance(0.5), "reads": self.reads(text) + self.reads(text)[:1], "json": self.saved(text, name, kind), "context": ["one", "two"]}
        while True:
            text = self.definition() if self.chance(0.85) else self.some(*real)[1]
            if self.chance(0.4): text = self.damaged(text)
            text = text.replace("\0", "0")
            kind = self.some(None, "system", "game")
            yield {"op": "config", "filename": "f.settings", "text": text, "kind": kind, "big_endian": self.chance(0.4), "reads": self.reads(text), "json": self.saved(text, "f.settings", kind if self.chance(0.95) else "other"), "context": ["c"]}

    # ---- single settings

    def setting_json(self):
        calls, _ = from_source_tests()
        yield from (c for c in calls if c["op"] == "setting_json")
        good = {"name": "A", "size": "BYTE", "length": 1, "order": 0, "values": {"0": "Off", "1": "On"}, "current": 1, "readonly": False, "default": None}
        ask = lambda j: {"op": "setting_json", "filename": "f", "json": source.enc(j), "context": ["at", "x"]}
        yield ask(good)
        for odd in self.ODD_VALUES: yield ask(odd)
        for key in good:
            yield ask({k: v for k, v in good.items() if k != key})
            for odd in self.ODD_VALUES: yield ask({**good, key: odd})
        yield ask({**good, "size": "NIBBLE", "length": 2})
        cond = {"name": "B", "values": [1, 2], "negate": True}
        for part in (cond, {**cond, "default": 3}):
            for key in part:
                for odd in self.ODD_VALUES:
                    yield ask({**good, "readonly": {**part, key: odd}})
                    yield ask({**good, "default": [part, {**part, key: odd}]})
        while True:
            base = {**good, "readonly": self.some(True, False, cond), "default": self.some(None, 3, "4", [{**cond, "default": 1}] * self.few(3)), "size": self.some("BYTE", "NIBBLE"), "name": self.some(*self.WORDS), "length": self.some(1, 1, 2, "4", True)}
            yield ask(self.spoil(base) if self.chance(0.8) else base)

    def unicode(self):
        """Every character there is: how it is quoted, and whether it counts as a digit, a space or the end of a line."""
        ask = lambda **k: {"op": "setting_json", "filename": "f", "context": [], "json": source.enc({"name": "A", "size": "BYTE", "length": 1, "order": 0, "values": {}, **k})}
        text = [chr(c) for c in range(0x110000) if not 0xD800 <= c < 0xE000]
        for i in range(0, len(text), 4096): yield ask(length=["".join(text[i:i + 4096])])
        digits = [c for c in text if unicodedata.decimal(c, None) is not None]
        spaces = [c for c in text if c.isspace() or len(f"a{c}b".splitlines()) > 1]
        near = {chr(ord(c) + by) for c in digits + spaces for by in (-1, 1) if ord(c) + by >= 0}
        for c in sorted({*digits, *spaces, *near, *self.r.sample(text, 300)}): yield ask(length=f" 1{c}", order=f"{c}2")
        for i in range(0, len(spaces)): yield {"op": "config", "filename": "f", "text": f"A{spaces[i]}: byte, read-only{spaces[i]}B{spaces[i]}: byte,{spaces[i]}0 - x{spaces[i]}"}

    def setting(self, names=("A", "b", "B", "C")):
        value = lambda: {"i": str(self.some(0, 1, 2, 3, 200, 256, -3, 1 << 33) if self.chance(0.2) else self.few(4))} if self.chance(0.97) else self.chance(0.5)
        ints = lambda: [str(self.few(4)) for _ in range(self.few(3))]
        size = self.some("BYTE", "BYTE", "NIBBLE", "NIBBLE")
        group = lambda: ["f", "s", [[self.some(*names), ints(), self.chance(0.4), value()] for _ in range(self.few(4))]]
        return {"name": self.some(*names), "order": {"i": str(self.few(5))}, "size": size, "length": {"i": str(1 if size == "NIBBLE" else self.some(1, 1, 1, 1, 2, 4, 4, 3 if self.chance(0.2) else 1))},
                "read_only": self.some(True, False, False, ["f", "s", self.some(*names), ints(), self.chance(0.5)]), "values": [[str(i), self.some("Off", "On", "x") + str(i // 2)] for i in range(self.r.randint(0 if self.chance(0.1) else 1, 5))],
                "current": self.some(None, value()), "default": self.some(None, value(), group())}

    def state(self):
        calls, _ = from_source_tests()
        yield from (c for c in calls if c["op"] == "state")
        ro, cond, group = ["f", "s", "A", ["1"], True], ["A", ["1"], True, {"i": "5"}], ["f", "s", [["A", ["1"], True, {"i": "5"}]]]
        for fn, base in (("eq_read_only", ro), ("eq_condition", cond), ("eq_group", group)):
            yield {"op": "state", "fn": fn, "a": base, "b": base}
            yield {"op": "state", "fn": fn, "a": base, "b": base, "same": True}
            for i in range(len(base)):
                other = copy.deepcopy(base)
                other[i] = {str: lambda v: v + "x", bool: lambda v: not v, list: lambda v: v + v, dict: lambda v: {"i": "6"}}[type(other[i])](other[i])
                yield {"op": "state", "fn": fn, "a": base, "b": other}
        while True:
            all_ = [self.setting() for _ in range(self.few(6))]
            fn = self.some("read_only", "default", "defaults", "to_bytes", "to_bytes", "length", "from_config")
            r = {"op": "state", "fn": fn, "filename": "f", "settings": all_, "kind": self.some(None, "game"), "big_endian": self.chance(0.4)}
            if fn == "read_only": r["condition"] = ["f", "s", self.some("a", "b", "z"), ["1", "2"], self.chance(0.5)]
            if fn == "default": r["condition"] = ["f", "s", [[self.some("a", "b", "z", "y", "w"), [str(self.few(3))], self.chance(0.3), {"i": "9"}] for _ in range(self.few(5))]]
            if fn == "from_config": r["data"] = self.bytes(self.few(8)).hex()
            yield r

    # ---- the manager

    def manager(self):
        built = NaomiSettingsManager(source.BUILT_IN)
        serials = [f[:4].encode() for f in definitions() if f != "system.settings"]
        for s in serials + [b"ABC0", b"BZZ9", b"\xff\0\0\0", b"system", b"", b"BBG"]:
            for fn in ("files_for_serial", "from_serial"): yield {"op": "manager", "fn": fn, "data": s.hex()}
        yield {"op": "manager", "fn": "files"}
        homes = {}
        for name, files in {"empty": {}, "missing": None, "no_system": {"BBG0.settings": "A: byte, read-only"}, "bad_text": {"system.settings": b"\xff", "BBG0.settings": b"\xfe"}, "bad_game": {"system.settings": definitions()["system.settings"], "BBG0.settings": "A", "BAC0.settings": "A: 43 bytes, read-only", "BAU0.settings": "\n".join(["A: 4 bytes, read-only"] * 11), "BDF0.settings": "", "x.txt": ""}}.items():
            homes[name] = path = f"{SCRATCH}/{name}"
            if files is None: continue
            os.makedirs(path, exist_ok=True)
            for f, text in files.items():
                with open(f"{path}/{f}", "wb") as out: out.write(text if isinstance(text, bytes) else text.encode())
            if name == "bad_game": os.makedirs(f"{path}/dir.settings", exist_ok=True)
        rom = NaomiRom(NaomiRom.default().data); rom.serial = b"BBG0"
        saved = source.enc(built.from_serial(b"BBG0").to_json())
        for home in (None, *homes.values()):
            for s in serials + [b"ABC0"]: yield {"op": "manager", "fn": "from_serial", "directory": home, "data": s.hex()}
            yield {"op": "manager", "fn": "files", "directory": home}
            for data in (rom.data, b"", b"NAOMI"):
                yield {"op": "manager", "fn": "files_for_rom", "directory": home, "data": data.hex()}
                yield {"op": "manager", "fn": "from_rom", "directory": home, "data": data.hex(), "region": 0}
            for data in (NaomiEEPRom.default(b"BBG0").data, NaomiEEPRom.default(b"BBG0", game_defaults=bytes(17)).data, NaomiEEPRom.default(b"ABC0").data, NaomiEEPRom.default(b"ABC0", game_defaults=b"12").data, NaomiEEPRom.default(b"\xff\0\0\0").data, bytes(128), b""):
                for fn, file in (("files_for_eeprom", False), ("from_eeprom", False), ("from_eeprom", True)): yield {"op": "manager", "fn": fn, "directory": home, "data": data.hex(), "file": file}
            yield {"op": "manager", "fn": "from_json", "directory": home, "json": saved, "context": ["c"]}
        plain = built.from_serial(b"BBG0").to_json()
        for key in ("serial", "game", "system"):
            for odd in self.ODD_VALUES + ["BZZ9", "éééé", "éé", "BBG0x"]: yield {"op": "manager", "fn": "from_json", "json": source.enc({**plain, key: odd}), "context": []}
        for path in sorted(__import__("glob").glob(os.environ.get("BOOTY_TEST_ROMS", "/roms") + "/*")):
            with open(path, "rb") as f: data = f.read(0x500)
            for region in range(5): yield {"op": "manager", "fn": "from_rom", "data": data.hex(), "region": region, "system_edits": [[7, {"i": "26"}]]}
        while True:
            s = self.some(*serials, b"ABC0")
            edits = lambda: [[self.few(99), self.some(None, {"i": str(self.few(5))}, {"i": str(self.some(255, 256, 4, 27))})] for _ in range(self.few(4))]
            r = {"op": "manager", "system_edits": edits(), "game_edits": edits()}
            how = self.few(4)
            if how == 0: r.update(fn="from_serial", data=s.hex())
            elif how == 1:
                head = NaomiRom(self.header_bytes())
                r.update(fn="from_rom", data=head.data.hex(), region=self.few(4))
            elif how == 2:
                d = built._serial_to_config(built.files, s)
                n = len(d.defaults) if d else 0
                e = bytearray(NaomiEEPRom.default(s, game_defaults=bytes(self.few(4) for _ in range(n if self.chance(0.9) else n + 1)) if n else None).data)
                if self.chance(0.1): e[self.few(127)] ^= 1
                r.update(fn="from_eeprom", data=e.hex(), file=self.chance(0.3))
            else:
                j = built.from_serial(s).to_json()
                r.update(fn="from_json", json=source.enc(self.spoil(j) if self.chance(0.7) else j), context=["c"])
            if self.chance(0.1): r["serial"] = self.some(b"BBG0", b"\xffabc", b"BZZ9").hex()
            yield r

    # ---- the editor's rules

    def editor(self):
        def ask(system, game, steps, save=True, serial=b"BBG0"): return {"op": "editor", "filename": "f", "serial": serial.hex(), "system": system, "game": game, "steps": steps, "save": save}

        def keys(n):
            return [[self.few(1), self.some(["up"], ["down"], ["down"], ["left"], ["right"], ["right"], ["click", self.few(20)], ["choose", self.few(20), self.few(9)], ["choose", self.few(20), None] if self.chance(0.1) else ["right"])] for _ in range(n)]
        real = {n: [source.d_setting(s) for s in S.SettingsConfig.from_data(n, t).settings] for n, t in definitions().items()}
        only = dict(self.setting(), read_only=True)
        yield ask([], [], []); yield ask([only], [], []); yield ask([], [only], [])
        for save in (False, True):
            for name in real:
                for walk in (["down"] * 20 + ["up"] * 25, ["right"] * 40 + ["left"] * 40, ["down", "right"] * 20, ["up", "left"]):
                    yield ask(real["system.settings"], real[name], [[p, [k]] for k in walk for p in (0, 1)], save)
        built = NaomiSettingsManager(source.BUILT_IN)
        while True:
            if self.chance(0.5):
                w = built.from_serial(self.some(*[f[:4].encode() for f in real if f != "system.settings"]))
                system, game = ([source.d_setting(s) for s in g.settings] for g in (w.system, w.game))
            else:
                system, game = ([self.setting() for _ in range(self.few(5))] for _ in range(2))
                if self.chance(0.7):
                    for s in system + game:
                        s["current"] = None
                        if not isinstance(s["read_only"], bool): s["read_only"][2] = self.some(*[x["name"] for x in (system if s in system else game)])
            yield ask(system, game, keys(self.few(30)), self.chance(0.7))

    # ---- preparing a game to send

    FREE_PLAY = ["system", "Coin Assignments", "#27 (Free Play)"]

    def choices(self, serial):
        """A few settings anyone could change."""
        built, out = NaomiSettingsManager(source.BUILT_IN).from_serial(serial), []
        for part in ("system", "game"):
            open_ = [s for s in getattr(built, part).settings if s.read_only is False and s.values]
            for s in self.r.sample(open_, min(len(open_), self.few(4))): out.append([part, s.name, self.some(*s.values.values())])
        # The first setting of a name is the one that is meant.
        return out

    def send(self):
        def ask(data, size, patches, choices, region=1, sram=None, more=()):
            look = [[0, 0x1000], [size - 0x100, size + 0x20000]] + [[at - at % 16, at + 0x100] for at, _ in more]
            return {"op": "send", "image": {"sparse": size, "set": [[0, bytes(data).hex()], *more], "look": look, "whole": size < 1 << 21},
                    "patches": patches, "choices": choices, "region": region, "sram": sram}
        # The two games that are protected, with nothing in them but what their patches look for.
        for name, serial in (("CrazyTaxi_noprotect.binpatch", b"BAC0"), ("Jambo_Safari_noprotect.binpatch", b"BAU0")):
            lines = patch_files()[name]
            size = source.BinaryDiff.size(lines)
            for new in (0, 1):
                spots = []
                for line in lines:
                    if line.startswith("#"): continue
                    at, change = line.split(":")
                    if int(at, 16) >= 0x500: spots.append([int(at, 16), change.split("->")[new].replace(" ", "")])
                game = self.game(0x500, serial=serial, sections=[[0x500, 0x100, 0x0C021000]])
                for patches in ([], [lines]):
                    for choices in (None, [], [self.FREE_PLAY]): yield ask(game, size, patches, choices, more=spots)
                    yield ask(game, size, patches, None, sram=[32768, "01"], more=spots)
                yield ask(game, size + 1, [], [], more=spots)
            yield ask(game, size, [], [])
        damaged = self.game(0x500)
        damaged[0] = 0
        for choices, sram in ((None, None), ([], None), (None, [32768, "01"])): yield ask(damaged, 0x1000, [], choices, sram=sram)
        while True:
            serial = self.some(*[f[:4].encode() for f in definitions() if f != "system.settings"], b"ABC0")
            size = self.some(0x500, 0x1000, 0x9000, 1 << 20)
            data = self.game(size, serial=serial) if size < 0x10000 else self.game(0x500, serial=serial, sections=[[0x500, 0x100, 0x0C021000]] * self.some(1, 2, 7, 8))
            now, patches = bytes(data) + bytes(size - len(data)), []
            for _ in range(self.few(3)):
                new = bytearray(now)
                at = self.r.randrange(0x500, size) if size > 0x500 else 0x480
                piece = self.bytes(self.r.randint(1, 40))
                new[at:at + len(piece)] = piece[:size - at]
                patches.append([l for l in source.BinaryDiff.diff(now, bytes(new))])
                if self.chance(0.7): now = bytes(new)
            if self.chance(0.4) and size < 0x10000: data = bytearray(now)  # already in the file, all of them
            if self.chance(0.1): patches.append(["# File size: 77", "0: 4E -> 4E"])
            patches = [p for p in patches if any(not l.startswith("#") for l in p)]
            yield ask(data, size, patches, self.choices(serial) if self.chance(0.8) else None, self.few(4), self.some(None, [32768, self.bytes(3).hex()]))
