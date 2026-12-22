"""Cases for settings.settings and naomi.settings.settings."""
import json

from gen_rom import REGIONS, make_eeprom, make_header, raw
from values import b

NAMES = ["Alpha", "Beta", "Gamma Ray", "Delta", "Eps: ilon".replace(":", ""), "Zeta"]


def definition(text, data=None, more=()):
    steps = [{"op": "sc.from_data", "as": "c", "filename": "T.settings", "data": text}, {"op": "dump", "h": "c"}, {"op": "sc.defaults", "h": "c"}]
    for d in data or ():
        steps += [{"op": "sc.from_data", "as": "c", "filename": "T.settings", "data": text}, {"op": "st.from_config", "as": "s", "config": "c", "data": b(d), **dict(more)},
                  {"op": "dump", "h": "s"}, {"op": "st.length", "h": "s"}, {"op": "st.to_bytes", "h": "s"}, {"op": "st.str", "h": "s"}]
    return steps


ODD = [
    "", "\n\n", "# only a comment", "   # indented comment", "A: byte, 0 - Off, 1 - On", "A: byte\n 0 - Off\n 1 - On", "A:\n byte\n 0 - x", "A: byte,\n 0 - x", "0 - x\nA: byte", "A: byte\n: 0 - x", ": byte, 0 - x", "A: B: byte, 0 - x",
    "A: 0 - x", "A:", "A: ,", "A: byte", "A: byte, read-only", "A: read-only", "A: byte, read-only, 5 - five", "A: 1 byte, 0 - x", "A: 2 bytes, 0 - x", "A: 3 bytes, 0 - x", "A: 4 bytes, 0 - x", "A: 0 bytes, 0 - x", "A: -1 bytes, 0 - x", "A: x bytes, 0 - x", "A:  2   bytes , 0 - x",
    "A: 1_0 bytes, 0 - x", "A: ٢ bytes, 0 - x", "A: 2.0 bytes, 0 - x", "A: nibble, 0 - x\nB: nibble, 1 - y", "A: half-byte, 0 - x\nB: half-byte, 1 - y", "A: half-byte, 0 - x", "A: half-byte, 0 - x\nB: byte, 0 - x", "A: 2 half-bytes, 0 - x", "A: 2 nibbles, 0 - x", "A: 1 nibble, 0 - x\nB: 1 half-byte, 0 - x",
    "A: byte, nibble, 0 - x\nB: nibble, 0 - x", "A: 2 bytes, byte, 0 - x", "A: byte, values are 1 to 5", "A: byte, values are 5 to 1", "A: byte, values are 1 to 5 in hex", "A: 2 bytes, values are fe to 102 in hex", "A: half-byte, values are 0 to f in hex\nB: half-byte, values are 9 to c", "A: byte, value is 5", "A: byte, value is ff in hex",
    "A: byte, 1 to 3", "A: byte, 1 0 to 1 2", "A: byte, 1 to 3 to 5", "A: byte, 1 to 3 - x", "A: byte, 0 - x to y", "A: byte, zz - x", "A: byte, zz", "A: byte, values are", "A: byte, values are 1 to", "A: byte, 0 -", "A: byte, 0-x", "A: byte, - x", "A: byte, 0 - a - b", "A: byte, -5", "A: byte, 0 - x, 0 - y", "A: byte, 1 - z, 0 - x, 1 - y",
    "A: byte, 100 - big", "A: byte, 0x1f - hex", "A: byte, 1_0 - under", "A: byte, 0 - Off\\, really", "A: byte, 0 - a\\-b", "A: byte, 0 - a\\\\b", "A\\: B: byte, 0 - x", "A: byte, 0 - x\\", "A: byte, 0 - \\é", "A: byte, 0 - __ESCAPED__QQ==__", "A: byte, 0 - __ESCAPED__zz", "A: byte, 0 - __ESCAPED__!__", "A: byte, 0 - __ESCAPED__/w==__", "A: byte, 0 - __ESCAPED__QUI=__",
    "A: byte, default is 5, 0 - x", "default: byte, 0 - x", "A: default is 5, byte, 0 - x", "A: default is 0500, 2 bytes, 0 - x", "A: byte, default is 5, default is 6, 0 - x", "A: byte, default is 0506, 0 - x", "A: 2 bytes, default is 0506, 0 - x", "A: 2 bytes, default is 5, 0 - x", "A: 2 bytes, default is 05 06 07, 0 - x", "A: 2 bytes, default is 050, 0 - x", "A: 4 bytes, default is 01 02 03 04, 0 - x", "A: 4 bytes, default is 01 02 03, 0 - x", "A: 4 bytes, default is 0102030405, 0 - x",
    "A: 3 bytes, default is 010203, 0 - x", "A: 3 bytes, default is 01, 0 - x", "A: nibble, default is 12, 0 - x\nB: nibble, default is 1234, 0 - x", "A: byte, default is , 0 - x", "A: byte, default is, 0 - x", "A: byte, default, 0 - x", "A: byte, defaults is 5, 0 - x", "A: byte, my default is 5, 0 - x", "A: byte, default is zz, 0 - x", "A: byte, default is \t0 \t5, 0 - x", "A: byte, default is -1, 0 - x", "A: byte, default is +1, 0 - x",
    "A: byte, 0 - x\nB: byte, default is 1 if A is 0, default is 2 if A is 1, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if A is 0 or 1, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 unless A is 0, 0 - y", "A: byte, 0 - x\nB: byte, default is 5, default is 1 if A is 0, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if A is 0, default is 5, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if A is zz, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if A, 0 - y",
    "A: byte, 0 - x\nB: byte, default is 1 if a is 0, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if Nope is 0, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if A is 5, default is 2 if Nope is 0, 0 - y", "B: byte, default is 1 if A is 3, 0 - y\nA: byte, 3 - x, default is 3", "A: byte, default is 1 if A is 0, 0 - x", "A: byte, default is 1 if B is 0, 0 - x\nB: byte, default is 1 if A is 0, 0 - x",
    "A: byte, 0 - x\nB: byte, default is value of A, 0 - y", "A: byte, 0 - x, default is fe\nB: byte, default is value of A + 5, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A - 1, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A + zz, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A - zz, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A + 1 - zz, 0 - y",
    "A: byte, 0 - x\nB: 2 bytes, default is value of A + 1, 0 - y", "A: byte, 0 - x\nB: 2 bytes, default is value of A - 1 if A is 0, 0 - y", "A: byte, 0 - x\nB: 4 bytes, default is value of A - 1 if A is 0 or 1, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if X is 0, default is 2 if Y is 0, default is 3 if Z is 0, 0 - y", "A - 1: byte, 0 - x\nB: byte, default is value of A - 1, 0 - y", "A+b: byte, 0 - x\nB: byte, default is value of A+b, 0 - y", "A+b: byte, 0 - x\nB: byte, default is value of A+b + 1, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A + 1 - 2, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A - 1 + 2, 0 - y",
    "A: byte, 0 - x\nB: byte, default is value of A if A is 0 or 3, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A + 1 if A is ff, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A if C is 0, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A unless A is 0, 0 - y", "A: byte, 0 - x\nB: default is value of A, byte, 0 - y", "A: byte, 0 - x\nB: byte, default is 5, default is value of A, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A, default is 5, 0 - y", "A: byte, 0 - x\nB: 3 bytes, default is value of A, 0 - y", "A: byte, 0 - x\nB: byte, default is the value of A, 0 - y", "A: byte, 0 - x\nB: byte, default is value of Nope, 0 - y",
    "A: byte, 0 - x\nB: nibble, default is value of A, 0 - y\nC: nibble, default is value of A + 1, 0 - y", "A: byte, 0 - x\nB: byte, default is value of A + 1ff, 0 - y", "A: byte, 0 - x\nB: byte, default is 1 if A is 0, default is value of A, 0 - y",
    "A: byte, 0 - x\nB: byte, read-only if A is 0, 0 - y", "A: byte, 0 - x\nB: byte, read-only unless A is 0 or 1, 0 - y", "A: byte, 0 - x\nB: byte, read-only if A is 0", "A: byte, 0 - x\nB: byte, read-only if A, 0 - y", "A: byte, 0 - x\nB: byte, not read-only, 0 - y", "A: byte, 0 - x\nB: byte, read-only if Nope is 0, 0 - y", "A: byte, 0 - x\nB: byte, read-only, read-only if A is 0, 0 - y", "A: byte, 0 - x\nB: byte, read-only if A is zz, 0 - y", "A: byte, 0 - x\nB: byte, read-only maybe, 0 - y", "A: byte, 0 - x\nB: byte, read-only if A is 0 is 1, 0 - y", "A is B: byte, 0 - x\nB: byte, read-only if A is B is 0, 0 - y",
    "A: byte, 0 - x\nB: byte, display before A, 0 - y", "A: byte, 0 - x\nB: byte, display after A, 0 - y\nC: byte, display after A, 0 - z", "A: byte, display after B, 0 - x\nB: byte, display after A, 0 - y", "A: byte, display after Nope, 0 - x", "A: byte, display after A, 0 - x", "A: byte, 0 - x\nB: byte, display near A, 0 - y", "A: byte, 0 - x\nB: byte, please display after A, 0 - y", "A: byte, 0 - x\nB: byte, display after a, 0 - y", "A: byte, 0 - x\nB: byte, display after C, 0 - y\nC: byte, display before A, 0 - y", "A: byte, 0 - x\nB: byte, display before A, display after A, 0 - y", "A: byte, 0 - x\nB: byte, display before Q after A, 0 - y",
    "A: byte, 0 - x\nA: byte, 1 - y", "A: byte, 0 - x\nA: byte, 1 - y\nB: byte, display after A, 0 - z", "a: byte, 0 - x\nA: byte, 1 - y\nB: byte, default is 7 if A is 1, default is 8 if A is 0, 0 - z", "My byte: byte, 0 - x", "A: byte, 0 - one byte", "A: byte, 0 - 2 bytes", "A: byte, 0 - my default", "A: byte, 0 - display", "A: byte, 0 - read-only",
    "A: byte, 0 - x\r\nB: byte, 0 - y\r\n", "A: byte, 0 - x\rB: byte, 0 - y", "A: byte, 0 - x\x0bB: byte, 0 - y", "A: byte, 0 - x\x0cB: byte, 0 - y", "A: byte, 0 - x\x1cB: byte, 0 - y", "A: byte, 0 - x\u0085B: byte, 0 - y", "A: byte, 0 - x\u2028B: byte, 0 - y", "\ufeffA: byte, 0 - x", "\u00a0A\u2003: byte, 0 - x", "\u2003\nA: byte, 0 - x", "A:\tbyte,\t0\t-\tx", "É ß: byte, 0 - ünï", "İ: byte, 0 - x\nB: byte, default is 1 if i̇ is 0, 0 - y",
    "A: byte, 0 - x #tail", "A: byte\n#0 - x\n 1 - y", "A: byte,,0 - x", "A: byte,0 - x,", "A: Byte, 0 - x", "A: bytes, 0 - x", "A: 2bytes, 0 - x", "A: two bytes", "A: 2 kilobytes, 0 - x", "A: 2 bytes long, 0 - x", "A: unit bytes, 0 - x",
]


def setting_text(r, names, name):
    size = r.choice(["byte", "byte", "1 byte", "2 bytes", "4 bytes"])
    bits = [size]
    top = {"b": 255, "1": 255, "2": 65535, "4": 0xFFFFFFFF}[size[0]]
    others = [x for x in names if x != name] or names
    if r.random() < .25:
        bits.append("read-only" if r.random() < .5 else f"read-only {r.choice(['if', 'unless'])} {r.choice(others)} is {' or '.join('%x' % r.randrange(4) for _ in range(r.randrange(1, 3)))}")
    k = r.random()
    if k < .4:
        width = r.choice([2, 2, {255: 2, 65535: 4, 0xFFFFFFFF: 8}[top]])
        bits.append("default is " + raw(r, width // 2).hex(" "))
    elif k < .55:
        o = r.choice(others)
        v = r.randrange(4)
        bits += [f"default is {r.randrange(256):02x} {w} {o} is {v:x}" for w in ("if", "unless")]
    elif k < .65:
        bits.append(f"default is {r.randrange(256):02x} if {r.choice(others)} is {r.randrange(4)}")
    elif k < .72 and top == 255:
        bits.append(f"default is value of {r.choice(others)}{r.choice(['', ' + 1', ' - 3', ' + f0'])}")
    if r.random() < .2:
        bits.append(f"display {r.choice(['before', 'after'])} {r.choice(others)}")
    if r.random() < .3:
        lo = r.randrange(8)
        bits.append(f"values are {lo:x} to {lo + r.randrange(20):x}{r.choice(['', ' in hex'])}")
    else:
        bits += [f"{v:x} - choice {v}" for v in range(r.randrange(0 if r.random() < .05 else 1, 5))]
    return f"{name}: {', '.join(bits)}"


def random_definition(r):
    names = r.sample(NAMES, r.randrange(1, 6))
    lines = []
    for name in names:
        if r.random() < .2:
            lines += [f"{name}: half-byte, default is {r.randrange(16):x}, 0 - x, 1 - y", f"{name} low: half-byte, {r.choice(['read-only', 'values are 0 to f'])}, default is {r.randrange(256):x}"]
        else:
            lines.append(setting_text(r, names, name))
    if r.random() < .06:
        lines.insert(r.randrange(len(lines) + 1), "Lonely: nibble, 0 - x")
    return "\n".join(lines)


def text_size(text):
    n = 0
    for line in text.splitlines():
        size = line.split(":", 1)[-1].strip()
        n += 0.5 if size.startswith(("half", "nibble")) else int(size[0]) if size[:1].isdigit() else 1
    return int(n)


SETTING = {"name": "A", "order": 0, "size": "BYTE", "length": 1, "values": {"0": "x", "1": "y"}, "current": 1, "readonly": False, "default": None}
COND = {"name": "B", "values": [1, 2], "negate": False}


def json_edits():
    bad = [None, "x", 1, True, [], {}, 1.5, "12", " 7 ", "1_0", "0x10", -1, "-3", 2**40, "٣"]
    for key in SETTING:
        for v in bad:
            yield {**SETTING, key: v}
        yield {k: v for k, v in SETTING.items() if k != key}
    for v in ("byte", "UNKNOWN", "NIBBLE", "BYTE"):
        for length in (1, 2):
            yield {**SETTING, "size": v, "length": length}
    for v in ({"zz": "x"}, {"1": 5}, {"1": None}, {"1": [1]}, {" 1 ": "a", "1": "b"}, {"1.5": "x"}, {"-1": True}):
        yield {**SETTING, "values": v}
    for key in COND:
        for v in bad + [[None], ["1"], ["x"], [1.9], [True], [[1]]]:
            yield {**SETTING, "readonly": {**COND, key: v}}
            yield {**SETTING, "default": [{**COND, "default": 3, key: v}]}
        less = {k: v for k, v in COND.items() if k != key}
        yield {**SETTING, "readonly": less}
        yield {**SETTING, "default": [{**COND, "default": 1}, {**less, "default": 3}]}
    for v in bad:
        yield {**SETTING, "default": [{**COND, "default": v}]}
        yield {**SETTING, "default": [v]}
    yield {**SETTING, "readonly": COND, "default": [{**COND, "default": "9"}, {**COND, "default": 2}]}


def settings_cases(r, n):
    for text in ODD:
        yield "definition", definition(text, [b"\0", b"\1\2", bytes(2), bytes(range(8))])
    pair = "A: byte, 0 - x, default is 4\nB: 2 bytes, default is 0102, 0 - y\nC: 4 bytes, default is 01020304, 0 - z\nD: nibble, 0 - x, default is 5\nE: nibble, 0 - x, default is 6"
    for size in range(0, 10):
        for more in ({}, {"big_endian": True, "type": "game"}):
            yield "sizes", definition(pair, [bytes(range(0xF0, 0xF0 + size))], more)
    for t1, t2 in (("byte", "nibble"), ("nibble", "byte"), ("nibble", "nibble")):
        yield "lonely", definition(f"A: {t1}, 0 - x\nB: {t2}, 0 - x", [b"\x12", b"\x12\x34"])
    # Which value is written: current, default or neither, for each kind of read-only.
    for ro in ("", "read-only, ", "read-only if A is 1, ", "read-only unless A is 1, "):
        for df in ("", "default is 9, ", "default is 7 if A is 1, default is 8 if A is 2, "):
            for unit, length in (("byte", 1), ("2 bytes", 2)):
                text = f"A: byte, 0 - x, 1 - y\nB: {unit}, {ro}{df}0 - z"
                for a in (0, 1, 2):
                    steps = definition(text, [bytes([a]) + b"\5\0"[:length]])
                    for v in (None, 0, 5, 256, 65536, -1):
                        steps += [{"op": "st.set", "h": "s", "index": 1, "value": v}, {"op": "st.to_bytes", "h": "s"}]
                    steps += [{"op": "st.set", "h": "s", "index": 0, "value": None}, {"op": "st.to_bytes", "h": "s"}]
                    yield "choice", steps
    for v in (None, 0, 15, 16, 255, -1, 300):
        yield "nibble value", definition("A: nibble, 0 - x\nB: nibble, 0 - x", [b"\x12"]) + [{"op": "st.set", "h": "s", "index": 0, "value": v}, {"op": "st.to_bytes", "h": "s"}, {"op": "st.set", "h": "s", "index": 1, "value": v}, {"op": "st.to_bytes", "h": "s"}]
    # Settings built by hand reach states a definition file cannot.
    for size, length, order in (("UNKNOWN", 1, 0), ("NIBBLE", 2, 0), ("BYTE", 1, -1), ("BYTE", 3, 0), ("BYTE", 0, 0), ("NIBBLE", 0, 0), ("BYTE", 2, 0), ("NIBBLE", 1, 0)):
        for default in (None, 5, 256, -1):
            make = {"op": "setting.new", "as": "x", "name": "X", "order": order, "size": size, "length": length, "read_only": False, "values": [[0, "a"]], "default": default}
            yield "by hand", [make, {"op": "st.str", "h": "x"}, {"op": "setting.new", "as": "y", "name": "Y", "order": 5, "size": "BYTE", "length": 1, "read_only": True, "values": [], "current": 3, "default": None},
                              *[s for names in (["x"], ["x", "y"], ["y", "x"], ["x", "x"]) for s in ({"op": "st.of", "as": "s", "filename": "F", "settings": names}, {"op": "st.length", "h": "s"}, {"op": "st.to_bytes", "h": "s"}, {"op": "st.str", "h": "s"},
                                                                                                    {"op": "sc.of", "as": "c", "filename": "F", "settings": names}, {"op": "sc.defaults", "h": "c"}, {"op": "st.from_config", "config": "c", "data": b(bytes(1)), "as": "z"}, {"op": "st.from_config", "config": "c", "data": b(bytes(3)), "as": "z"})]]
    # JSON
    for v in json_edits():
        yield "setting json", [{"op": "setting.from_json", "as": "x", "filename": "F", "json": json.dumps(v), "context": ["here"]}, {"op": "dump", "h": "x"}, {"op": "st.str", "h": "x"}]
    text = "A: byte, 0 - x\nB: byte, read-only if A is 0, default is 3 if A is 0, 0 - y"
    whole = {"type": "game", "filename": "T.settings", "settings": [SETTING, {**SETTING, "name": "b", "current": 7}]}
    edits = [whole, {**whole, "type": "system"}, {**whole, "type": None}, {k: v for k, v in whole.items() if k != "type"}, {**whole, "settings": None}, {**whole, "settings": {}}, {**whole, "settings": []}, {**whole, "settings": [5]}, {**whole, "filename": None}, {**whole, "filename": "t.settings"}, {**whole, "filename": 5},
             {**whole, "settings": whole["settings"] + [{**SETTING, "name": "extra"}]}, {**whole, "settings": whole["settings"][:1]}, {**whole, "settings": [SETTING, {**SETTING, "name": "a", "current": 9}, whole["settings"][1]]}, {**whole, "settings": [SETTING, {**SETTING, "name": 5}]}, {**whole, "settings": [{**SETTING, "current": None}, whole["settings"][1]]}]
    for v in edits:
        for t in ("game", None):
            yield "settings json", [{"op": "sc.from_data", "as": "c", "filename": "T.settings", "data": text}, {"op": "st.from_json", "as": "s", "config": "c", "json": json.dumps(v), "context": ["top"], "type": t}, {"op": "dump", "h": "s"}, {"op": "st.to_bytes", "h": "s"}, {"op": "st.str", "h": "s"},
                                    {"op": "sc.blank", "as": "k"}, {"op": "st.from_json", "as": "s", "config": "k", "json": json.dumps(v), "type": t}, {"op": "dump", "h": "s"}, {"op": "st.str", "h": "s"}, {"op": "st.to_bytes", "h": "s"}]
    ro, df = ["F", "S", "N", [1], True], ["N", [1], True, 4]
    gr = ["F", "S", [df]]
    for kind, base in (("readonly", ro), ("default", df), ("group", gr)):
        yield "equal", [{"op": "cond.equal", "kind": kind, "other": kind, "a": base, "b": base, "same": True}, {"op": "cond.equal", "kind": kind, "other": kind, "a": base, "b": base}, {"op": "cond.equal", "kind": kind, "other": "readonly" if kind != "readonly" else "default", "a": base, "b": ro if kind != "readonly" else df},
                        *[{"op": "cond.equal", "kind": kind, "other": kind, "a": base, "b": [*base[:i], {str: "other", list: [], bool: False, int: 9}[type(base[i])], *base[i + 1:]]} for i in range(len(base))]]
    for _ in range(n):
        text = random_definition(r)
        size = text_size(text)
        steps = definition(text, [raw(r, max(0, size + r.choice([0, 0, 0, 0, 1, -1]))), bytes(r.randrange(4) for _ in range(size))], r.choice([{}, {"type": "game"}, {"big_endian": True}]))
        for _ in range(3):
            steps += [{"op": "st.set", "h": "s", "index": 0, "value": r.choice([None, 0, 1, 2, 3, 255])}, {"op": "st.to_bytes", "h": "s"}]
        yield "random", steps
    # Last, so that the numbers of the cases above stay: keys in other cases and keys written twice.
    good = json.dumps(SETTING)
    for key, value in SETTING.items():
        other = {"name": "zz", "order": 3, "size": "NIBBLE", "length": 2, "values": {"9": "n"}, "current": 9, "readonly": True, "default": 9}.get(key, value)
        for text in (good.replace(json.dumps(key) + ":", json.dumps(key.upper()) + ":", 1), json.dumps({**SETTING, key.upper(): other}), good[:-1] + f", {json.dumps(key)}: {json.dumps(other)}}}"):
            yield "json keys", [{"op": "setting.from_json", "as": "x", "filename": "F", "json": text, "context": ["here"]}, {"op": "dump", "h": "x"}, {"op": "st.str", "h": "x"}]




def manager_cases(r, n):
    probe = [{"op": "dump", "h": "w"}, {"op": "st.str", "h": "w"}, {"op": "mg.to_eeprom", "h": "m", "settings": "w"}]
    built = {"op": "mg.new", "as": "m", "files": "builtin"}
    known = [b"BAC0", b"BAU0", b"BBG0", b"BBN1", b"BDF0", b"BDM0"]
    yield "files", [built, {"op": "mg.files", "h": "m"}, *[{"op": "mg.files_for_serial", "h": "m", "serial": b(s)} for s in (*known, b"BXXX", b"", b"\xff123", b"syst")]]
    for s in (*known, b"BXXX", b"BXX", b"", b"\xff\0\1\2", b"../a", b"a\0bc"):
        yield "from serial", [built, {"op": "mg.from_serial", "as": "w", "h": "m", "serial": b(s)}, *probe]
        for g in REGIONS if s in (b"BBG0", b"BXXX") else REGIONS[:1]:
            yield "from rom", [built, {"op": "rom.new", "as": "r", "data": b(make_header(serial=s.ljust(4, b"0")[:4]))}, {"op": "mg.files_for_rom", "h": "m", "rom": "r"}, {"op": "mg.from_rom", "as": "w", "h": "m", "rom": "r", "region": g}, *probe]
    for data in (b"", make_eeprom(r, b"BBG0", blank=True), make_eeprom(r, b"BXXX", blank=True), make_eeprom(r, b"BXXX", game=b"abc"), make_eeprom(r, b"BDF0", game=bytes(32)), make_eeprom(r, b"BDF0", game=bytes(3)), make_eeprom(r, b"\xffABC", blank=True), make_eeprom(r, b"BXXX", game=b"")):
        yield "from eeprom", [built, {"op": "mg.files_for_eeprom", "h": "m", "data": b(data)}, {"op": "mg.from_eeprom", "as": "w", "h": "m", "data": b(data)}, *probe,
                              {"op": "fb.new", "as": "f", "data": b(data)}, {"op": "mg.files_for_eeprom", "h": "m", "data": {"h": "f"}}, {"op": "mg.from_eeprom", "as": "w", "h": "m", "data": {"h": "f"}}, *probe]
    system = "Serial: 4 bytes, read-only\nRest: 4 bytes, read-only\nRest2: 4 bytes, read-only\nRest3: 4 bytes, values are 0 to 3"
    sys_eeprom = "First: byte, values are 0 to 20\nSerial: 4 bytes, read-only\nA: byte, 9 - nine\nB: 2 bytes, 0 - x\nC: 4 bytes, 0 - x\nD: 4 bytes, 0 - x"
    game = "Mode: byte, default is 2, 0 - a, 1 - b, 2 - c\nLinked: byte, default is value of Mode + 1, read-only\nWide: 2 bytes, default is 0102, 0 - x"
    enc = {k: v.encode() for k, v in {"system.settings": sys_eeprom, "BXXX.settings": game}.items()}
    sets = {
        "good": enc, "no system": {"BXXX.settings": enc["BXXX.settings"]}, "no game": {"system.settings": enc["system.settings"]}, "bad system": {**enc, "system.settings": b"nonsense"}, "short system": {**enc, "system.settings": b"A: byte, 0 - x"},
        "other system": {**enc, "system.settings": system.encode()}, "bad game": {**enc, "BXXX.settings": b"A: bite, 0 - x"}, "empty game": {**enc, "BXXX.settings": b""}, "not utf8": {**enc, "BXXX.settings": b"A: byte, 0 - \xff\xfe"}, "system not utf8": {**enc, "system.settings": b"\xff"}, "windows": {k: v.replace(b"\n", b"\r\n") for k, v in enc.items()}, "old mac": {k: v.replace(b"\n", b"\r") for k, v in enc.items()},
        "bom": {**enc, "BXXX.settings": b"\xef\xbb\xbf" + enc["BXXX.settings"]}, "42 bytes": {**enc, "BXXX.settings": "\n".join(f"S{i}: byte, default is {i:x}, 0 - x" for i in range(42)).encode()}, "43 bytes": {**enc, "BXXX.settings": "\n".join(f"S{i}: byte, default is {i:x}, 0 - x" for i in range(43)).encode()},
        "46 bytes": {**enc, "BXXX.settings": "\n".join(f"S{i}: byte, default is {i:x}, 0 - x" for i in range(46)).encode()}, "50 bytes": {**enc, "BXXX.settings": "\n".join(f"S{i}: byte, default is {i:x}, 0 - x" for i in range(50)).encode()}, "lonely": {**enc, "BXXX.settings": b"A: nibble, 0 - x"},
    }
    for name, files in sets.items():
        new = {"op": "mg.new", "as": "m", "files": [[k, b(v)] for k, v in files.items()] + [["notes.txt", b(b"x")], ["x.SETTINGS", b(b"x")]], "folders": ["dir.settings"]}
        yield "folder " + name, [new, {"op": "mg.files", "h": "m"}, {"op": "mg.from_serial", "as": "w", "h": "m", "serial": b(b"BXXX")}, *probe, *[s for v in (0, 1, None, 256) for s in ({"op": "st.set_current", "h": "w", "section": "game", "index": 0, "value": v}, {"op": "st.set_current", "h": "w", "section": "system", "index": 2, "value": v}, probe[2])],
                                {"op": "mg.from_json", "as": "w", "h": "m", "json": json.dumps({"serial": "BXXX", "game": {}, "system": {}})}]
    # JSON for a whole EEPROM.
    one = lambda name, cur, size=1, order=0: {**SETTING, "name": name, "current": cur, "length": size, "order": order}  # noqa: E731
    js = {"serial": "BXXX", "system": {"type": "system", "filename": "system.settings", "settings": [one("First", 16), one("Serial", 0x58585842, 4), one("A", 9), one("B", 1, 2), one("C", 2, 4), one("D", 3, 4)]},
          "game": {"type": "game", "filename": "BXXX.settings", "settings": [one("Mode", 1), one("Linked", 9), one("Wide", 500, 2)]}}
    new = {"op": "mg.new", "as": "m", "files": [[k, b(v)] for k, v in enc.items()]}
    odd = [js, {}, {**js, "serial": "BXX"}, {**js, "serial": 5}, {**js, "serial": "éXXX"}, {**js, "serial": "BYYY"}, {**js, "serial": "BYYY", "game": {"type": "game", "settings": []}}, {**js, "game": None}, {**js, "system": []}, {**js, "system": js["game"]}, {**js, "game": {**js["game"], "settings": js["game"]["settings"][:1]}}, {**js, "game": {**js["game"], "settings": [{**one("Mode", 1), "size": "x"}]}}]
    for v in odd:
        for ctx in (None, [], ["file"]):
            yield "from json", [new, {"op": "mg.from_json", "as": "w", "h": "m", "json": json.dumps(v), "context": ctx}, *probe]
    for i in range(n):
        s = r.choice(known)
        steps = [built, {"op": "mg.from_serial", "as": "w", "h": "m", "serial": b(s)}, probe[2]]
        for _ in range(4):
            steps += [{"op": "st.set_current", "h": "w", "section": r.choice(["game", "system"]), "index": r.randrange(9), "value": r.choice([None, 0, 1, 2, 3, 0x1A, 0x1B, 255])}, probe[2]]
        yield "random builtin", steps
        text = random_definition(r)
        size = text_size(text)
        new = {"op": "mg.new", "as": "m", "files": [["system.settings", b(enc["system.settings"])], ["BXXX.settings", b(text.encode())]]}
        yield "random", [new, {"op": "mg.from_serial", "as": "w", "h": "m", "serial": b(b"BXXX")}, *probe, {"op": "mg.from_eeprom", "as": "w", "h": "m", "data": b(make_eeprom(r, b"BXXX", game=raw(r, size)))}, *probe,
                         {"op": "st.set_current", "h": "w", "section": "game", "index": 0, "value": r.randrange(4)}, probe[2]]


def patch_file_cases(r, n):
    """The patch files that come with the tools, read and tried against a small file."""
    from original import SRC
    for path in sorted((SRC / "patches").iterdir()):
        try:
            lines = path.read_text().splitlines()
        except UnicodeDecodeError:
            continue
        yield path.name, [{"op": "diff.size", "lines": lines}, {"op": "diff.description", "lines": lines}, {"op": "diff.needed_amount", "lines": lines}, {"op": "diff.can_patch", "data": b(b"NAOMI"), "lines": lines}, {"op": "diff.can_patch", "data": b(b"NAOMI"), "lines": lines, "ignore_size_differences": True}]


SUITES = {"settings.settings": (settings_cases, 150), "naomi.settings": (manager_cases, 25), "patch files": (patch_file_cases, 0)}

