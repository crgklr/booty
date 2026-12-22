"""The judge's own side: the unmodified source, called the same way as the port.

Every function here answers one request as crates/rom/examples/parity does, but
with the original code. Expected values come from nowhere else.
"""
import contextlib, copy, datetime, hashlib, importlib, io, json, os, struct, sys, tempfile, types, zlib
from enum import Enum

from arcadeutils import BinaryDiff, BinaryDiffException, ByteUtil, FileBytes
import naomi, naomi.settings, settings.settings as S
from naomi import (NaomiEEPRom, NaomiEEPRomException, NaomiExecutable, NaomiRom, NaomiRomException, NaomiRomRegionEnum,
                   NaomiRomSection, NaomiRomVersionEnum, NaomiSettingsPatcher, NaomiSettingsPatcherException)
from naomi import eeprom as eeprom_module, rom as rom_module, rom_patch
from naomi.settings import NaomiSettingsManager, NaomiSettingsWrapper
from naomi.settings.settings import NaomiSettingTypeEnum

BUILT_IN = naomi.settings.get_default_settings_directory()


# ---- values -------------------------------------------------------------------------------------------------

def short(b):
    b = bytes(b)
    return b.hex() if len(b) <= 2048 else [len(b), hashlib.sha1(b).hexdigest()]


def enc(v):
    if v is None or isinstance(v, (bool, str)): return v
    if isinstance(v, int): return {"i": str(v)}
    if isinstance(v, float): return {"f": repr(v)}
    if isinstance(v, (list, tuple)): return [enc(x) for x in v]
    if isinstance(v, dict): return {"o": [[k if isinstance(k, str) else str(k), enc(x)] for k, x in v.items()]}
    raise TypeError(type(v))


def dec(v):
    if v is None or isinstance(v, (bool, str)): return v
    if isinstance(v, list): return [dec(x) for x in v]
    (tag, inner), = v.items()
    if tag == "i": return int(inner)
    if tag == "f": return float(inner)
    return {k: dec(x) for k, x in inner}


def kind(e):
    m = str(e)
    if isinstance(e, NaomiRomException): return ["rom", m]
    if isinstance(e, NaomiEEPRomException): return ["eeprom", m]
    if isinstance(e, NaomiSettingsPatcherException): return ["patcher", m]
    if isinstance(e, BinaryDiffException): return ["diff", m]
    if isinstance(e, S.SettingsParseException): return ["parse", m, e.filename]
    if isinstance(e, S.SettingsSaveException): return ["save", ordered(m), e.filename]
    if isinstance(e, S.JSONParseException): return ["json", m, list(e.context)]
    if isinstance(e, UnicodeError): return ["encoding"]
    if isinstance(e, NotImplementedError): return ["unsupported", m]
    if isinstance(e, UnboundLocalError): return ["unbound"]
    if isinstance(e, ValueError): return ["value"]
    if isinstance(e, (TypeError, AttributeError)): return ["type"]
    if isinstance(e, LookupError): return ["lookup", m] if m.startswith("FileBytes") else ["lookup"]
    if isinstance(e, struct.error): return ["struct"]
    if isinstance(e, (MemoryError, OverflowError)): return ["limit"]
    if isinstance(e, OSError): return ["io"]
    if type(e) is Exception: return ["exception", m]
    raise e


def ordered(message):
    """The source lists these names in the order of a set, which changes from run to run. The judge sorts them."""
    head, mark, rest = message.partition("Perhaps you misspelled one of ")
    names, comma, tail = rest.rpartition(", or you forgot a value?")
    if not mark or not comma: return message
    names = sorted(n for part in names.split(" or ") for n in part.split(", "))
    return head + mark + " or ".join(names) + comma + tail


def wrap(fn, *a, **k):
    try: return {"ok": fn(*a, **k)}
    except Exception as e: return {"err": kind(e)}


@contextlib.contextmanager
def said():
    """What the source prints."""
    lines, out = [], io.StringIO()
    with contextlib.redirect_stdout(out): yield lines
    lines.extend(out.getvalue().splitlines())


def temp(data):
    f = tempfile.TemporaryFile()
    f.write(data)
    f.flush()
    return f


def whole(f):
    f.seek(0)
    return f.read()


def filled(v):
    if isinstance(v, str): return bytes.fromhex(v)
    n, p = v[0], bytes.fromhex(v[1])
    return (p * (n // len(p) + 1))[:n]


def H(v): return None if v is None else bytes.fromhex(v)


# ---- plain functions -----------------------------------------------------------------------------------------

def util(r):
    a, b, f = H(r["a"]), H(r.get("b", "")), getattr(ByteUtil, r["fn"])
    out = f(a, b) if r["fn"].startswith("combine") else f(a)
    return [x.hex() for x in out] if isinstance(out, tuple) else out.hex()


def constants(r):
    P = NaomiSettingsPatcher
    return {
        "regions": [[x.name, x.value] for x in NaomiRomRegionEnum], "versions": [[x.name, x.value] for x in NaomiRomVersionEnum],
        "header_length": NaomiRom.HEADER_LENGTH, "sram_location": P.SRAM_LOCATION, "sram_size": P.SRAM_SIZE,
        "eeprom_size": P.EEPROM_SIZE, "max_trojan_size": P.MAX_TROJAN_SIZE, "chunk_size": BinaryDiff.CHUNK_SIZE,
        "io_size": FileBytes.IO_SIZE, "no_file": S.NO_FILE,
        "sizes": [x.name for x in S.SettingSizeEnum if x is not S.SettingSizeEnum.UNKNOWN],
        "definitions": [[name, short(open(f"{naomi.settings.get_default_settings_directory()}/{name}", "rb").read())] for name in sorted(os.listdir(naomi.settings.get_default_settings_directory())) if name.endswith(".settings")],
        "kinds": [x.value for x in NaomiSettingTypeEnum], "trojan": short(naomi.get_default_trojan()),
    }


# ---- images --------------------------------------------------------------------------------------------------

def open_file(spec):
    if "rom" in spec: return open(spec["rom"], "rb")
    if "sparse" not in spec: return temp(H(spec["hex"]))
    f = temp(b"")
    f.truncate(spec["sparse"])
    for at, new in spec["set"]:
        f.seek(at)
        f.write(H(new))
    f.flush()
    return f


def open_image(spec):
    f = open_file(spec)
    image = FileBytes(f)
    for step in spec.get("before", []): step_file([image], step)
    return image


def contents(image):
    out = temp(b"")
    image.write_changes(out)
    written = whole(out)
    return [short(image[:]), short(written), short(written)]


def dump_file(image, spec):
    if "look" not in spec: return contents(image)
    out = [len(image)] + [short(image[a:b]) for a, b in spec["look"]]
    if spec.get("whole"):
        # As the NetDIMM code does it (netdimm/netdimm.py, NetDimm.crc).
        crc = 0
        for at in range(0, len(image), 0x8000): crc = zlib.crc32(image[at:at + 0x8000], crc)
        out.append(~crc & 0xFFFFFFFF)
    return out


def load_plain(spec):
    if "hex" in spec: return H(spec["hex"])
    with open(spec["rom"], "rb") as f: return f.read(spec.get("limit", -1))


def subject(r):
    """The image a request works on, and how to show one like it."""
    spec = r["image"]
    if r.get("file"): return open_image(spec), lambda image: dump_file(image, spec)
    return load_plain(spec), short


def diff(r):
    fn, lines = r["fn"], r.get("lines", [])
    if fn == "size":
        n = BinaryDiff.size(lines)
        return None if n is None else str(n)
    if fn == "description": return BinaryDiff.description(lines)
    if fn == "needed_amount": return str(BinaryDiff.needed_amount(lines))
    image, dump = subject(r)
    if fn == "diff": return BinaryDiff.diff(image, open_image(r["other"]) if r.get("file") else load_plain(r["other"]))
    options = {k: v for k, v in (("reverse", r.get("reverse")), ("ignore_size_differences", r.get("ignore"))) if v}
    if fn == "patch": return dump(BinaryDiff.patch(image, lines, **options))
    return list(BinaryDiff.can_patch(image, lines, **options))


def step_file(images, step):
    name, i, *a = step
    image = images[i % len(images)]
    if name == "clone": images.append(image.clone())
    elif name == "append": image.append(H(a[0]))
    elif name == "append_image": image.append(images[a[0] % len(images)])
    elif name == "plus": images.append(image + H(a[0]))
    elif name == "plus_image": images.append(image + images[a[0] % len(images)])
    elif name == "truncate": image.truncate(a[0])
    elif name == "len": return len(image)
    elif name == "at": return image[a[0]]
    elif name == "slice": return short(image[slice(*a)])
    elif name == "set_at": image[a[0]] = a[1]
    elif name == "set_slice": image[slice(*a[:3])] = H(a[3])
    elif name == "search": return image.search(H(a[0]), start=a[1], end=a[2])
    elif name == "search_image": return image.search(images[a[0] % len(images)])
    elif name == "write_to":
        out = temp(H(a[0]))
        image.write_changes(out)
        return short(whole(out))
    elif name == "write_back": image.write_changes()
    elif name == "handle": return short(whole(image.handle))
    else: raise KeyError(name)


def file_bytes(r):
    images = [open_image(r["image"])]
    return [wrap(step_file, images, s) for s in r["steps"]]


# ---- header --------------------------------------------------------------------------------------------------

def dump_exe(e): return [e.entrypoint, [[s.offset, s.length, s.load_address, repr(s)] for s in e.sections], repr(e)]
def load_exe(v): return NaomiExecutable(v[0], [NaomiRomSection(*s) for s in v[1]])


DEFAULTS = ["apply_settings", "force_vertical", "force_silent", "chute", "coin_setting", "coin_1_rate", "coin_2_rate", "credit_rate", "bonus", "sequences"]


def dump_defaults(d): return [d.region.value] + [getattr(d, k) for k in DEFAULTS] + [repr(d)]
def load_defaults(v): return rom_module.NaomiEEPROMDefaults(NaomiRomRegionEnum(v[0]), *v[1:10], list(v[10]))


def step_header(rom, step):
    name, value = step[0], step[1] if len(step) > 1 else None
    if not name.startswith("set_"):
        got = getattr(rom, name)
        if name == "version": return got.value
        if name == "names": return [got[k] for k in sorted(got, key=lambda k: k.value)]
        if name == "defaults": return [dump_defaults(got[k]) for k in sorted(got, key=lambda k: k.value)]
        if name == "date": return [got.year, got.month, got.day, str(got)]
        if name == "serial": return got.hex()
        if name == "regions": return [x.value for x in got]
        if name.endswith("executable"): return dump_exe(got)
        return got
    R = NaomiRomRegionEnum
    name = name[4:]
    if name == "version": value = NaomiRomVersionEnum(value)
    elif name == "names": value = {R(k): v for k, v in value}
    elif name == "defaults": value = {R(k): load_defaults(v) for k, v in value}
    elif name == "date": value = datetime.date(*value)
    elif name == "serial": value = H(value)
    elif name == "regions": value = [R(x) for x in value]
    elif name.endswith("executable"): value = load_exe(value)
    elif name == "sequencetexts": value = list(value)
    return [wrap(setattr, rom, name, value), rom.data.hex()]


def header(r):
    rom = NaomiRom.default() if r.get("default") else NaomiRom(subject(r)[0])
    return [rom.data.hex()] + [wrap(step_header, rom, s) for s in r["steps"]]


# ---- EEPROM -------------------------------------------------------------------------------------------------

def step_eeprom(e, parts, step):
    name, *a = step
    if name == "data": return e.data[:].hex()
    if name == "serial": return e.serial.hex()
    if name == "length": return e.length
    if name == "set_length": e.length = a[0]
    elif name in ("system", "game"): parts.append(getattr(e, name))
    elif name == "set_system": e.system = H(a[0])
    elif name == "set_game": e.game = H(a[0])
    elif name == "get": return e[a[0]]
    elif name == "slice": return e[slice(*a)].hex()
    elif name == "set": e[a[0]] = a[1]
    elif name == "set_slice": e[slice(*a[:3])] = H(a[3])
    else:
        p, a = parts[a[0] % len(parts)], a[1:]
        if name == "part": return [p.name, p.valid, p.data.hex()]
        if name == "part_set_data": p.data = H(a[0])
        elif name == "part_get": return p[a[0]]
        elif name == "part_slice": return p[slice(*a)].hex()
        elif name == "part_set": p[a[0]] = a[1]
        elif name == "part_set_slice": p[slice(*a[:3])] = H(a[3])
        else: raise KeyError(name)


def eeprom(r):
    fn, data = r["fn"], H(r.get("data", ""))
    if fn == "crc": return NaomiEEPRom.crc(data).hex()
    if fn == "validate":
        return NaomiEEPRom.validate(FileBytes(temp(data)) if r.get("file") else data, serial=H(r.get("serial")))
    if fn == "default":
        e = NaomiEEPRom.default(H(r["serial"]), system_defaults=load_defaults(r["system"]) if r.get("system") else None, game_defaults=H(r.get("game")))
    else:
        e = NaomiEEPRom(FileBytes(temp(data)) if r.get("file") else data)
    parts, out = [e.system, e.game], []
    for step in r["steps"]:
        answer = wrap(step_eeprom, e, parts, step)
        out.append(answer)
        if answer.get("err") == ["exception", "Logic error!"]: return out
    return out + [contents(e.data) if r.get("file") else e.data.hex()]


# ---- patching games -----------------------------------------------------------------------------------------

def generic(r):
    image, dump = subject(r)
    return dump(getattr(naomi, r["fn"])(image))


def step_patcher(p, step, dump):
    name, *a = step
    if name == "data": return dump(p.data)
    if name == "serial": return p.serial.hex()
    if name == "rom": return p.rom.data.hex()
    if name == "rom_set_serial":
        p.rom.serial = H(a[0])
        return None
    if name in ("has_eeprom", "has_sram"): return getattr(p, name)
    if name == "eeprom_info":
        i = p.eeprom_info
        return i and [i.enable_debugging, i.date.year, i.date.month, i.date.day]
    if name in ("get_eeprom", "get_sram"):
        b = getattr(p, name)()
        return b if b is None else b.hex() if name == "get_eeprom" else short(b)
    silent = len(a) > 2 and a[2]
    with said() as lines:
        if name == "put_eeprom": answer = wrap(p.put_eeprom, H(a[0]), enable_debugging=a[1], verbose=not silent)
        else: answer = wrap(p.put_sram, filled(a[0]), verbose=not silent)
    return [answer, lines]


def patcher(r):
    fn = r["fn"]
    image, dump = subject(r)
    t = r.get("trojan")
    trojan = None if t is None else naomi.get_default_trojan() if t == "default" else filled(t)
    if fn == "steps":
        p = NaomiSettingsPatcher(image, trojan)
        return [wrap(step_patcher, p, s, dump) for s in r["steps"]]
    if fn == "get_config":
        a, b, c, d = rom_patch.get_config(image, start=r.get("start"), end=r.get("end"))
        return [a, b, c, list(d)]
    if fn in ("change", "patch_bytesequence") and r.get("file"): image = image.clone()
    if fn == "change": return dump(rom_patch.change(image, H(r["bytes"]), r["at"]))
    if fn == "patch_bytesequence": return dump(rom_patch.patch_bytesequence(image, r["sentinel"], H(r["bytes"])))
    head = NaomiRom(H(r["header"])) if r.get("header") else None
    with said() as lines:
        if fn == "add_or_update_section":
            answer = wrap(naomi.add_or_update_section, image, r["location"], filled(r["section"]), header=head, verbose=True)
        else:
            answer = wrap(naomi.add_or_update_trojan, image, trojan, r["debug"], r["options"], datachunk=H(r["chunk"]), header=head, verbose=True)
    if "ok" in answer: answer = wrap(dump, answer["ok"])
    return [answer, head and head.data.hex(), lines]


# ---- settings ------------------------------------------------------------------------------------------------

def d_int(v): return enc(v)
def d_ro(c): return [c.filename, c.setting, c.name, [str(v) for v in c.values], c.negate]
def l_ro(v): return S.ReadOnlyCondition(v[0], v[1], v[2], [int(x) for x in v[3]], v[4])
def l_cond(v): return S.DefaultCondition(v[0], [int(x) for x in v[1]], v[2], dec(v[3]))
def d_group(g): return [g.filename, g.setting, [[c.name, [str(v) for v in c.values], c.negate, enc(c.default)] for c in g.conditions]]
def l_group(v): return S.DefaultConditionGroup(v[0], v[1], [l_cond(c) for c in v[2]])


def d_setting(s):
    return {
        "name": s.name, "order": enc(s.order), "size": s.size.name, "length": enc(s.length),
        "read_only": d_ro(s.read_only) if isinstance(s.read_only, S.ReadOnlyCondition) else s.read_only,
        "values": [[str(k), v] for k, v in s.values.items()], "current": enc(s.current),
        "default": d_group(s.default) if isinstance(s.default, S.DefaultConditionGroup) else enc(s.default),
    }


def l_setting(v):
    ro, de = v["read_only"], v["default"]
    return S.Setting(v["name"], dec(v["order"]), S.SettingSizeEnum[v["size"]], dec(v["length"]), l_ro(ro) if isinstance(ro, list) else ro,
                     {int(k): x for k, x in v["values"]}, dec(v["current"]), l_group(de) if isinstance(de, list) else dec(de))


def brief(text): return text if len(text.encode()) <= 20_000 else short(text.encode())


def show_setting(s):
    """A setting as an answer. The rules of a long default are hashed: one that copies another can have 65,536."""
    if not isinstance(s.default, S.DefaultConditionGroup) or len(s.default.conditions) <= 300: return d_setting(s)
    rules, hash = s.default.conditions, hashlib.sha1()
    for c in rules: hash.update(f"{c.name}|{','.join(map(str, c.values))}|{int(c.negate)}|{json.dumps(enc(c.default), separators=(',', ':'))}\n".encode())
    s = copy.copy(s)
    s.default = S.DefaultConditionGroup(s.default.filename, s.default.setting, [])
    return {**d_setting(s), "rules": [len(rules), hash.hexdigest()]}


def show_json(text, value): return [brief(text), enc(value) if len(text.encode()) <= 20_000 else None]


def d_settings(s):
    return {
        "filename": s.filename, "kind": s.type, "endian": s.endian, "settings": [show_setting(x) for x in s.settings],
        "length": wrap(lambda: s.length), "bytes": wrap(lambda: s.to_bytes().hex()), "json": show_json(json.dumps(s.to_json(), indent=2), s.to_json()), "text": brief(str(s)),
    }


def edit(s, edits):
    for i, v in edits or []:
        if s.settings: s.settings[i % len(s.settings)].current = dec(v)


def config(r):
    make = lambda: S.SettingsConfig.blank() if r.get("blank") else S.SettingsConfig.from_data(r["filename"], r["text"])
    c, k, big = make(), r.get("kind"), r.get("big_endian", False)
    out = {
        "config": [c.filename, [show_setting(s) for s in c.settings]], "defaults": wrap(lambda: c.defaults.hex()),
        "names": [brief(repr(s)) for s in c.settings], "reads": [],
    }

    def read(q):
        s = S.Settings.from_config(make(), H(q["data"]), type=k, big_endian=big)
        first = d_settings(s)
        edit(s, q.get("edits"))
        return [first, d_settings(s)]
    for q in r.get("reads", []): out["reads"].append(wrap(read, q))
    if r.get("json") is not None:
        out["from_json"] = wrap(lambda: d_settings(S.Settings.from_json(make(), dec(r["json"]), r.get("context", []), type=k, big_endian=big)))
    return out


def setting_json(r):
    s = S.Setting.from_json(r["filename"], dec(r["json"]), r.get("context", []))
    return [show_setting(s), str(s), enc(s.to_json())]


def state(r):
    fn, all_ = r["fn"], [l_setting(s) for s in r.get("settings", [])]
    if fn == "read_only": return l_ro(r["condition"]).evaluate(all_)
    if fn == "default": return enc(l_group(r["condition"]).evaluate(all_))
    if fn.startswith("eq_"):
        load = {"eq_read_only": l_ro, "eq_condition": l_cond, "eq_group": l_group}[fn]
        a = load(r["a"])
        b = a if r["a"] == r["b"] and r.get("same") else load(r["b"])
        if (a == b) == (a != b): raise AssertionError("== and != agree")
        return a == b
    if fn == "defaults": return S.SettingsConfig(r["filename"], all_).defaults.hex()
    if fn == "from_config":
        c = S.SettingsConfig(r["filename"], all_)
        read = wrap(lambda: d_settings(S.Settings.from_config(c, H(r["data"]), type=r.get("kind"), big_endian=r.get("big_endian", False))))
        return [read, [c.filename, [show_setting(s) for s in c.settings]]]  # the values stay in the config
    s = S.Settings(r["filename"], all_, type=r.get("kind"), big_endian=r.get("big_endian", False))
    return s.to_bytes().hex() if fn == "to_bytes" else s.length


def d_naomi(w):
    return {
        "serial": w.serial.hex(), "system": d_settings(w.system), "game": d_settings(w.game),
        "text": wrap(lambda: show_json(repr(w), w.to_json())),
    }


def manager(r):
    m, fn, data = NaomiSettingsManager(r.get("directory") or BUILT_IN), r["fn"], H(r.get("data", ""))
    if fn == "files": return sorted(m.files)
    if fn == "files_for_serial": return sorted(m.files_for_serial(data))
    if fn == "files_for_rom": return sorted(m.files_for_rom(NaomiRom(data)))
    if fn == "files_for_eeprom": return sorted(m.files_for_eeprom(data))
    if fn == "from_serial": w = m.from_serial(data)
    elif fn == "from_rom": w = m.from_rom(NaomiRom(data), NaomiRomRegionEnum(r["region"]))
    elif fn == "from_eeprom": w = m.from_eeprom(FileBytes(temp(data)) if r.get("file") else data)
    else: w = m.from_json(dec(r["json"]), r.get("context"))
    first = d_naomi(w)
    edit(w.system, r.get("system_edits"))
    edit(w.game, r.get("game_edits"))
    if r.get("serial") is not None: w.serial = H(r["serial"])
    written = wrap(lambda: m.to_eeprom(w).hex())
    back = wrap(lambda: d_naomi(m.from_json(w.to_json())))
    return [first, d_naomi(w), written, back]


# ---- the editor ---------------------------------------------------------------------------------------------

def editor(r):
    from dragoncurses.input import Buttons, KeyboardInputEvent, Keys
    from naomi.settings import editor as E
    load = lambda k: S.Settings(r["filename"], [l_setting(s) for s in r[k]])
    original = NaomiSettingsWrapper(H(r["serial"]), load("system"), load("game"))
    serial = original.serial.decode("ascii")
    keys = {"up": Keys.UP, "down": Keys.DOWN, "left": Keys.LEFT, "right": Keys.RIGHT}
    out = []

    def show(page):
        g = lambda n: getattr(page, "_SettingsComponent__" + n)
        all_ = g("all_settings")
        if not all_ or not g("settings"):
            return [g("container")._LabelComponent__text, [], [enc(s.current) for s in all_]]
        rows = [[l.text, i.selected, i.focus, i.visible, list(i.options)] for l, i in zip(g("labels"), g("inputs"))]
        assert all(l.visible == i.visible for l, i in zip(g("labels"), g("inputs")))
        return [None, rows, [enc(s.current) for s in all_]]

    def press(page, step):
        name, *a = step
        if name in keys: page.handle_input(KeyboardInputEvent(keys[name]))
        else:
            inputs = page._SettingsComponent__inputs
            one = inputs[a[0] % len(inputs)]
            if name == "click": one.callback(one, Buttons.LEFT)
            else:
                one.selected = "\0no such label" if a[1] is None else one.options[a[1] % len(one.options)]
                # Any key the page does not use makes it take over what is shown.
                page.handle_input(KeyboardInputEvent("x"))
        return show(page)

    def execute(scene, context):
        """Stands in for the terminal: opens the scene's pages and presses the keys."""
        s = context["settings"]
        pages = [E.SettingsComponent(serial, s.system), E.SettingsComponent(serial, s.game)]
        out.extend(show(p) for p in pages)
        for i, step in r["steps"]:
            if out[i][0] is None: out.append(wrap(press, pages[i], step))
        if r.get("save"):
            class Loop:
                def exit(self): pass
            made = scene.__new__(scene)
            made.settings, made.main_loop = context, Loop()
            made.save_eeprom()
    real, E.execute = E.execute, execute
    try:
        if E.NaomiSettingsEditor(original).run() != bool(r.get("save")): raise AssertionError("wrong answer from run")
    finally: E.execute = real
    return out + [[d_settings(original.system), d_settings(original.game)]]


# ---- preparing a game to send ----------------------------------------------------------------------------------

def hostutils():
    """The source's netboot/hostutils.py, without the packages it needs only for talking to a cabinet."""
    if "netboot" not in sys.modules:
        netboot, psutil, netdimm = (types.ModuleType(n) for n in ("netboot", "psutil", "netdimm"))
        netboot.__path__ = [os.environ["PARITY_SOURCE"] + "/netboot"]
        for name in ("NetDimm", "NetDimmInfo", "NetDimmException", "NetDimmVersionEnum"): setattr(netdimm, name, type(name, (), {}))
        netdimm.NetDimmTargetEnum = Enum("NetDimmTargetEnum", "TARGET_NAOMI TARGET_CHIHIRO TARGET_TRIFORCE")
        sys.modules.update(netboot=netboot, psutil=psutil, netdimm=netdimm)
    return importlib.import_module("netboot.hostutils")


def prepared(r):
    """The image the source's own command line would send, given the patches that are not in the file yet."""
    host, image = hostutils(), open_image(r["image"])
    serial = lambda: NaomiRom(image[:0x500]).serial
    lists = list(r["patches"])
    if (r["choices"] is not None or r["sram"]) and serial() in (b"BAC0", b"BAU0"):
        # As the source's README asks for these two games.
        name = {b"BAC0": "CrazyTaxi_noprotect", b"BAU0": "Jambo_Safari_noprotect"}[serial()]
        with open(f"{os.environ['PARITY_SOURCE']}/patches/{name}.binpatch") as f: lists.insert(0, f.read().splitlines())
    for lines in lists:
        there = not BinaryDiff.can_patch(image, lines)[0] and BinaryDiff.can_patch(image, lines, reverse=True)[0]
        if there: continue
        with tempfile.NamedTemporaryFile("w", suffix=".binpatch") as f:
            f.write("\n".join(lines))
            f.flush()
            image = host._handle_patches(image, host.NetDimmTargetEnum.TARGET_NAOMI, [f.name], {})
    settings = {}
    if r["choices"] is not None:
        manager = NaomiSettingsManager(BUILT_IN)
        chosen = manager.from_rom(NaomiRom(image[:0x500]), NaomiRomRegionEnum(r["region"]))
        for part, name, label in r["choices"]:
            setting = next(s for s in getattr(chosen, part).settings if s.name == name)
            setting.current = next(k for k, v in setting.values.items() if v == label)
        settings[host.SettingsEnum.SETTINGS_EEPROM] = manager.to_eeprom(chosen)
    if r["sram"]: settings[host.SettingsEnum.SETTINGS_SRAM] = filled(r["sram"])
    with contextlib.redirect_stdout(io.StringIO()): return host._handle_patches(image, host.NetDimmTargetEnum.TARGET_NAOMI, [], settings)


def send(r):
    image = prepared(r)
    # What goes out is what these pieces hold (netdimm/netdimm.py, NetDimm.__upload_file).
    # A slice of any other shape can miss changes: see deviations.md.
    sent = lambda a, b: b"".join(image[at:at + 0x8000] for at in range(a - a % 0x8000, min(b, len(image)), 0x8000))[a % 0x8000:][:b - a]
    out = dump_file(image, {**r["image"], "look": []})
    return out[:1] + [short(sent(a, b)) for a, b in r["image"]["look"]] + out[1:]


OPS = {f.__name__: f for f in (util, constants, diff, file_bytes, header, eeprom, generic, patcher, config, setting_json, state, manager, editor, send)}


def answer(request): return wrap(OPS[request["op"]], request)
