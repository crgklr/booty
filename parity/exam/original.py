"""Runs exam steps against the original Python code, unmodified, and writes down what happened."""
import contextlib
import hashlib
import io
import json
import os
import re
import sys
import tempfile
import traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORK = Path(os.environ.get("EXAM_WORK", HERE / "../../.cache/exam")).resolve()
SRC = WORK / "src"
ARC = WORK / "arcadeutils-0.1.11"
ROMS = Path(os.environ.get("BOOTY_TEST_ROMS", Path.home() / "Code/booty/roms"))
sys.dont_write_bytecode = True
sys.path[:0] = [str(SRC), str(ARC)]

import values  # noqa: E402
from peer import Clock, FakeNet, Hang  # noqa: E402
from values import blob, out  # noqa: E402

import arcadeutils  # noqa: E402
import naomi  # noqa: E402
import naomi.eeprom as ee  # noqa: E402
import naomi.generic_patch as gp  # noqa: E402
import naomi.rom as rom  # noqa: E402
import naomi.rom_patch as rp  # noqa: E402
import naomi.settings as ns  # noqa: E402
import netdimm  # noqa: E402
import netdimm.message as pk  # noqa: E402
import netdimm.netdimm as nd  # noqa: E402
import settings.settings as ss  # noqa: E402
from arcadeutils import BinaryDiff, ByteUtil, FileBytes  # noqa: E402

values.ASSETS["trojan"] = (SRC / "homebrew/settingstrojan/settingstrojan.bin").read_bytes()
DEFINITIONS = SRC / "naomi/settings/definitions"
REGIONS = {r.name: r for r in rom.NaomiRomRegionEnum}
VERSIONS = {v.name: v for v in rom.NaomiRomVersionEnum}
PEEK = {t.name: t for t in nd.PeekPokeTypeEnum}
FW = {v.name: v for v in nd.NetDimmVersionEnum}
TARGETS = {t.name: t for t in nd.NetDimmTargetEnum}
SECONDS = re.compile(r"\b(in|took) \S+ seconds")
ENV = ("NETDIMM_TIMEOUT_SECONDS", "ALTERNATE_TIMEOUT_HANDLING", "DEFAULT_TIMEOUT_HANDLING")

OPS = {}


def op(name):
    def add(fn):
        OPS[name] = fn
        return fn
    return add


def type_name(e):
    cls = type(e)
    return cls.__name__ if cls.__module__ in ("builtins", "_socket") or cls.__module__.split(".")[0] in ("naomi", "netdimm", "settings", "arcadeutils") else f"{cls.__module__}.{cls.__name__}"


def describe(e):
    frames = [f for f in traceback.extract_tb(e.__traceback__) if f.filename.startswith((str(SRC), str(ARC)))]
    last = frames[-1] if frames else None
    whole = traceback.extract_tb(e.__traceback__)[-1]
    source = bool(last and last.filename == whole.filename and last.lineno == whole.lineno and (last.line or "").startswith("raise"))
    r = {"type": type_name(e), "msg": str(e), "by": "source" if source else "python"}
    for a in ("filename", "context"):
        if source and hasattr(e, a):
            r[a] = out(getattr(e, a))
    if last:
        root = SRC if last.filename.startswith(str(SRC)) else ARC
        r["at"] = f"{os.path.relpath(last.filename, root)}:{last.lineno}"
    if e.__cause__ is not None:
        r["cause"] = describe(e.__cause__)
    return r


class Skip(Exception):
    """The step names something that is not there, so the original was not called."""


def nth(items, i):
    if i >= len(items):
        raise Skip
    return items[i]


class Case:
    def __init__(self, tmp):
        self.h = {}
        self.tmp = tmp
        self.files = []
        self.events = {}
        self.clock = Clock()
        self.net = FakeNet([], self.clock)

    # --- arguments
    def data(self, v):
        """Bytes, or a handle to a FileBytes or to bytes kept earlier."""
        if v is None:
            return None
        if "h" in v:
            return self.h[v["h"]]
        return blob(v)

    def file(self, data, mode="r+b"):
        path = os.path.join(self.tmp, f"f{len(self.files)}")
        with open(path, "wb") as f:
            f.write(data)
        f = open(path, mode)
        self.files.append((path, f))
        return f

    def clean(self, err):
        """Folder names made up for this run are not part of the answer."""
        err["msg"] = re.sub(re.escape(self.tmp) + r"/\w+/", "<folder>/", err["msg"])
        return err

    def close(self):
        for path, f in self.files:
            f.close()
            if path:
                os.unlink(path)

    def missing(self, step):
        """An object this step needs, but whose making failed earlier."""
        names = [step.get(k) for k in ("h", "header", "config", "rom", "settings")] + (step["settings"] if isinstance(step.get("settings"), list) else []) + [v.get("h") for v in step.values() if isinstance(v, dict)]
        return any(isinstance(n, str) and n not in self.h for n in names)

    def run(self, case):
        for name in ENV:
            os.environ.pop(name, None)
        if case.get("net") is not None:
            self.net = FakeNet(case["net"], self.clock)
        nd.socket, nd.time, pk.time = self.net, self.clock, self.clock
        pk.send_sequence, pk.recv_sequence = 1, -1
        for d in (pk.pending_received_chunks, pk.pending_received_sizes, pk.pending_received_msgids, pk.pending_received_timestamp):
            d.clear()
        results = []
        for step in case["steps"]:
            if self.missing(step):
                results.append({"skipped": True})
                continue
            self.events = {}
            text = io.StringIO()
            try:
                with contextlib.redirect_stdout(text):
                    value = OPS[step["op"]](self, step)
                    if "as" in step:
                        self.h[step["as"]] = value
                        value = None if not isinstance(value, bytes) else value
                r = {"ok": out(value)}
            except Skip:
                r = {"skipped": True}
            except (Exception, Hang) as e:
                r = {"hang": True} if isinstance(e, Hang) else {"err": self.clean(describe(e))}
            if text.getvalue():
                r["out"] = SECONDS.sub(r"\1 <time> seconds", text.getvalue())
            r.update(self.events)
            results.append(r)
            if "hang" in r:
                break
        for cm in reversed(self.h.pop("__open", [])):
            with contextlib.suppress(Exception):
                cm.__exit__(None, None, None)
        done = {"results": results}
        if case.get("net") is not None:
            done["wire"] = self.net.wire()
            done["info"] = {"socket": self.net.info, "seconds": round(self.clock.now - 1_000_000.0, 2)}
        return done


# --- arcadeutils
@op("fb.new")
def _(c, s):
    return FileBytes(c.file(blob(s["data"]), s.get("mode", "r+b")))


@op("fb.open")
def _(c, s):
    """One of the owner's game files, opened for reading only."""
    f = open(ROMS / s["game"], "rb")
    c.files.append((None, f))
    return FileBytes(f)


@op("sha256")
def _(c, s):
    whole, h = c.h[s["h"]], hashlib.sha256()
    for at in range(0, len(whole), 0x8000):
        h.update(whole[at:at + 0x8000])
    return h.hexdigest()


@op("keep")
def _(c, s):
    return blob(s["data"])


def slicer(s):
    return slice(s.get("start"), s.get("stop"), s.get("step"))


OPS["len"] = lambda c, s: len(c.h[s["h"]])
OPS["get"] = lambda c, s: c.h[s["h"]][s["i"]]
OPS["slice"] = lambda c, s: c.h[s["h"]][slicer(s)]
OPS["all"] = lambda c, s: c.h[s["h"]][:]
OPS["fb.set"] = lambda c, s: c.h[s["h"]].__setitem__(s["i"], s["value"])
OPS["fb.setslice"] = lambda c, s: c.h[s["h"]].__setitem__(slicer(s), blob(s["value"]))
OPS["fb.append"] = lambda c, s: c.h[s["h"]].append(c.data(s["data"]))
OPS["fb.truncate"] = lambda c, s: c.h[s["h"]].truncate(s["size"])
OPS["fb.clone"] = lambda c, s: c.h[s["h"]].clone()
OPS["fb.add"] = lambda c, s: c.h[s["h"]] + c.data(s["data"])
OPS["fb.search"] = lambda c, s: c.h[s["h"]].search(c.data(s["search"]), start=s.get("start"), end=s.get("end"))
OPS["fb.write"] = lambda c, s: c.h[s["h"]].write_changes()


@op("fb.write_new")
def _(c, s):
    f = c.file(blob(s["over"]) if "over" in s else b"")
    c.h[s["h"]].write_changes(f)
    return Path(f.name).read_bytes()


@op("fb.file")
def _(c, s):
    f = c.h[s["h"]].handle
    if f.writable():
        f.flush()
    return Path(f.name).read_bytes()


OPS["diff.diff"] = lambda c, s: BinaryDiff.diff(c.data(s["a"]), c.data(s["b"]))
OPS["diff.size"] = lambda c, s: BinaryDiff.size(s["lines"])
OPS["diff.description"] = lambda c, s: BinaryDiff.description(s["lines"])
OPS["diff.needed_amount"] = lambda c, s: BinaryDiff.needed_amount(s["lines"])


def flags(s):
    return {k: s[k] for k in ("reverse", "ignore_size_differences") if k in s}


OPS["diff.patch"] = lambda c, s: BinaryDiff.patch(c.data(s["data"]), s["lines"], **flags(s))[:]
OPS["diff.can_patch"] = lambda c, s: BinaryDiff.can_patch(c.data(s["data"]), s["lines"], **flags(s))
for _n in ("byteswap", "wordswap", "split16bithalves", "split8bithalves"):
    OPS["bytes." + _n] = lambda c, s, f=getattr(ByteUtil, _n): f(blob(s["data"]))
for _n in ("combine16bithalves", "combine8bithalves"):
    OPS["bytes." + _n] = lambda c, s, f=getattr(ByteUtil, _n): f(blob(s["upper"]), blob(s["lower"]))


# --- naomi.rom
OPS["rom.new"] = lambda c, s: rom.NaomiRom(c.data(s["data"]))
OPS["rom.default"] = lambda c, s: rom.NaomiRom.default()
OPS["rom.valid"] = lambda c, s: c.h[s["h"]].valid
OPS["rom.data"] = lambda c, s: c.h[s["h"]].data
OPS["rom.get"] = lambda c, s: getattr(c.h[s["h"]], s["field"])
OPS["rom.repr"] = lambda c, s: repr(getattr(c.h[s["h"]], s["field"]))


def executable(v):
    return rom.NaomiExecutable(v["entrypoint"], [rom.NaomiRomSection(o, n, a) for o, n, a in v["sections"]])


def defaults(v):
    return None if v is None else rom.NaomiEEPROMDefaults(**{**v, "region": REGIONS[v["region"]], "sequences": list(v["sequences"])})


def rom_value(field, v):
    if field == "version":
        return VERSIONS.get(v, v)
    if field == "names":
        return {REGIONS[k]: n for k, n in v}
    if field == "defaults":
        return {REGIONS[k]: defaults(d) for k, d in v}
    if field == "date":
        import datetime
        return datetime.date(*v)
    if field == "serial":
        return blob(v)
    if field == "regions":
        return [REGIONS[r] for r in v]
    if field.endswith("executable"):
        return executable(v)
    return list(v) if isinstance(v, list) else v


OPS["rom.set"] = lambda c, s: setattr(c.h[s["h"]], s["field"], rom_value(s["field"], s["value"]))

# --- naomi.eeprom
OPS["ee.new"] = lambda c, s: ee.NaomiEEPRom(c.data(s["data"]))
OPS["ee.default"] = lambda c, s: ee.NaomiEEPRom.default(blob(s["serial"]), defaults(s.get("system_defaults")), None if s.get("game_defaults") is None else blob(s["game_defaults"]))
OPS["ee.crc"] = lambda c, s: ee.NaomiEEPRom.crc(blob(s["data"]))
OPS["ee.validate"] = lambda c, s: ee.NaomiEEPRom.validate(c.data(s["data"]), serial=None if s.get("serial") is None else blob(s["serial"]))
OPS["ee.data"] = lambda c, s: c.h[s["h"]].data[:]
OPS["ee.serial"] = lambda c, s: c.h[s["h"]].serial
OPS["ee.length"] = lambda c, s: c.h[s["h"]].length
OPS["ee.set_length"] = lambda c, s: setattr(c.h[s["h"]], "length", s["value"])


def cell(v):
    return v if isinstance(v, int) else blob(v)


OPS["ee.set"] = lambda c, s: c.h[s["h"]].__setitem__(s["i"], cell(s["value"]))
OPS["ee.setslice"] = lambda c, s: c.h[s["h"]].__setitem__(slicer(s), blob(s["value"]))


@op("ee.section")
def _(c, s):
    owner, act = c.h[s["h"]], s["act"]
    if act == "assign":
        return setattr(owner, s["section"], blob(s["value"]))
    part = getattr(owner, s["section"])
    if act == "valid":
        return part.valid
    if act == "name":
        return part.name
    if act == "data":
        return part.data
    if act == "set_data":
        part.data = blob(s["value"])
    elif act == "get":
        return part[s["i"]]
    elif act == "slice":
        return part[slicer(s)]
    elif act == "set":
        part[s["i"]] = cell(s["value"])
    elif act == "setslice":
        part[slicer(s)] = blob(s["value"])


# --- naomi.generic_patch and naomi.rom_patch
OPS["gp.force_freeplay"] = lambda c, s: gp.force_freeplay(c.data(s["data"]))[:]
OPS["gp.force_no_attract_sound"] = lambda c, s: gp.force_no_attract_sound(c.data(s["data"]))[:]
OPS["gp.patch_rom"] = lambda c, s: gp._patch_rom(c.data(s["data"]), blob(s["search"]), blob(s["replace"]))[:]
OPS["gp.force_freeplay.keep"] = lambda c, s: gp.force_freeplay(c.data(s["data"]))
OPS["gp.force_no_attract_sound.keep"] = lambda c, s: gp.force_no_attract_sound(c.data(s["data"]))
OPS["diff.patch.keep"] = lambda c, s: BinaryDiff.patch(c.data(s["data"]), s["lines"], **flags(s))
OPS["sp.data.keep"] = lambda c, s: c.h[s["h"]].data
OPS["rp.get_default_trojan"] = lambda c, s: rp.get_default_trojan()


def header(c, s):
    return c.h[s["header"]] if s.get("header") else None


OPS["rp.add_or_update_section"] = lambda c, s: rp.add_or_update_section(c.data(s["data"]), s["location"], blob(s["section"]), header=header(c, s), verbose=s.get("verbose", False))[:]
OPS["rp.add_or_update_trojan"] = lambda c, s: rp.add_or_update_trojan(c.data(s["data"]), blob(s["trojan"]), s["debug"], s["options"], datachunk=None if s.get("datachunk") is None else blob(s["datachunk"]), header=header(c, s), verbose=s.get("verbose", False))[:]
OPS["rp.get_config"] = lambda c, s: rp.get_config(c.data(s["data"]), start=s.get("start"), end=s.get("end"))
OPS["rp.change"] = lambda c, s: rp.change(c.data(s["data"]), blob(s["value"]), s["loc"])[:]
OPS["rp.patch_bytesequence"] = lambda c, s: rp.patch_bytesequence(c.data(s["data"]), s["sentinel"], blob(s["replacement"]))[:]
OPS["sp.new"] = lambda c, s: rp.NaomiSettingsPatcher(c.data(s["rom"]), None if s.get("trojan") is None else blob(s["trojan"]))
OPS["sp.data"] = lambda c, s: c.h[s["h"]].data[:]
OPS["sp.header"] = lambda c, s: c.h[s["h"]].rom.data
for _n in ("serial", "has_eeprom", "eeprom_info", "has_sram"):
    OPS["sp." + _n] = lambda c, s, n=_n: getattr(c.h[s["h"]], n)
OPS["sp.get_eeprom"] = lambda c, s: c.h[s["h"]].get_eeprom()
OPS["sp.get_sram"] = lambda c, s: c.h[s["h"]].get_sram()
OPS["sp.put_eeprom"] = lambda c, s: c.h[s["h"]].put_eeprom(blob(s["eeprom"]), enable_debugging=s.get("enable_debugging", False), verbose=s.get("verbose", False))
OPS["sp.put_sram"] = lambda c, s: c.h[s["h"]].put_sram(blob(s["sram"]), verbose=s.get("verbose", False))


# --- settings.settings and naomi.settings
@op("sc.from_data")
def _(c, s):
    return ss.SettingsConfig.from_data(s["filename"], s["data"])


OPS["sc.blank"] = lambda c, s: ss.SettingsConfig.blank()
OPS["dump"] = lambda c, s: c.h[s["h"]]
OPS["sc.defaults"] = lambda c, s: c.h[s["h"]].defaults
OPS["st.from_config"] = lambda c, s: ss.Settings.from_config(c.h[s["config"]], blob(s["data"]), type=s.get("type"), big_endian=s.get("big_endian", False))
OPS["st.from_json"] = lambda c, s: ss.Settings.from_json(c.h[s["config"]], json.loads(s["json"]), list(s.get("context", [])), type=s.get("type"), big_endian=s.get("big_endian", False))
OPS["st.length"] = lambda c, s: c.h[s["h"]].length
OPS["st.to_bytes"] = lambda c, s: c.h[s["h"]].to_bytes()
OPS["st.str"] = lambda c, s: str(c.h[s["h"]])
OPS["setting.from_json"] = lambda c, s: ss.Setting.from_json(s["filename"], json.loads(s["json"]), list(s.get("context", [])))


@op("st.set_current")
def _(c, s):
    nth(getattr(c.h[s["h"]], s["section"]).settings, s["index"]).current = s["value"]


@op("st.set")
def _(c, s):
    nth(c.h[s["h"]].settings, s["index"]).current = s["value"]


@op("setting.new")
def _(c, s):
    return ss.Setting(s["name"], s["order"], ss.SettingSizeEnum[s["size"]], s["length"], s["read_only"], {k: v for k, v in s["values"]}, s.get("current"), s.get("default"))


@op("st.of")
def _(c, s):
    return ss.Settings(s["filename"], [c.h[x] for x in s["settings"]], type=s.get("type"), big_endian=s.get("big_endian", False))


@op("sc.of")
def _(c, s):
    return ss.SettingsConfig(s["filename"], [c.h[x] for x in s["settings"]])


@op("cond.equal")
def _(c, s):
    def make(k, v):
        if k == "readonly":
            return ss.ReadOnlyCondition(*v)
        if k == "default":
            return ss.DefaultCondition(*v)
        return ss.DefaultConditionGroup(v[0], v[1], [ss.DefaultCondition(*x) for x in v[2]])
    a, z = make(s["kind"], s["a"]), make(s["other"], s["b"])
    if s.get("same"):
        z = a
    return [a == z, a != z]


@op("mg.new")
def _(c, s):
    if s["files"] == "builtin":
        return ns.NaomiSettingsManager(ns.get_default_settings_directory())
    d = tempfile.mkdtemp(dir=c.tmp)
    for name, data in s["files"]:
        Path(d, name).write_bytes(blob(data))
    for name in s.get("folders", []):
        Path(d, name).mkdir()
    return ns.NaomiSettingsManager(d)


OPS["mg.files"] = lambda c, s: sorted(c.h[s["h"]].files)
OPS["mg.files_for_serial"] = lambda c, s: sorted(c.h[s["h"]].files_for_serial(blob(s["serial"])))
OPS["mg.files_for_rom"] = lambda c, s: sorted(c.h[s["h"]].files_for_rom(c.h[s["rom"]]))
OPS["mg.files_for_eeprom"] = lambda c, s: sorted(c.h[s["h"]].files_for_eeprom(c.data(s["data"])))
OPS["mg.from_serial"] = lambda c, s: c.h[s["h"]].from_serial(blob(s["serial"]))
OPS["mg.from_rom"] = lambda c, s: c.h[s["h"]].from_rom(c.h[s["rom"]], REGIONS[s["region"]])
OPS["mg.from_eeprom"] = lambda c, s: c.h[s["h"]].from_eeprom(c.data(s["data"]))
OPS["mg.from_json"] = lambda c, s: c.h[s["h"]].from_json(json.loads(s["json"]), s.get("context"))
OPS["mg.to_eeprom"] = lambda c, s: c.h[s["h"]].to_eeprom(c.h[s["settings"]])


# --- netdimm
@op("nd.new")
def _(c, s):
    for k, v in s.get("env", {}).items():
        os.environ[k] = v
    log = None
    if s.get("log") == "newline":
        def log(text, newline=True):
            c.events.setdefault("log", []).append([text, newline])
    elif s.get("log") == "end":
        def log(text, end="?"):
            c.events.setdefault("log", []).append([text, end != ""])
    elif s.get("log") == "fail":
        def log(text, **_):
            raise RuntimeError("log failed")
    return nd.NetDimm("127.0.0.1", FW.get(s.get("version")), TARGETS.get(s.get("target")), log, s.get("timeout"))


OPS["nd.state"] = lambda c, s: {k: getattr(c.h[s["h"]], k) for k in ("ip", "version", "target", "timeout")}
OPS["nd.repr"] = lambda c, s: repr(c.h[s["h"]])
OPS["nd.crc"] = lambda c, s: nd.NetDimm.crc(c.data(s["data"]))
OPS["nd.info"] = lambda c, s: c.h[s["h"]].info()


def progress(c, s):
    if not s.get("progress"):
        return None

    def call(at, total):
        c.events.setdefault("progress", []).append([at, total])
        if s["progress"] == len(c.events["progress"]) and s["progress"] is not True:
            raise RuntimeError("callback failed")
    return call


@op("nd.send")
def _(c, s):
    more = {k: s[k] for k in ("disable_crc_check", "disable_now_loading") if k in s}
    c.h[s["h"]].send(c.data(s["data"]), None if s.get("key") is None else blob(s["key"]), progress_callback=progress(c, s), **more)


OPS["nd.receive"] = lambda c, s: c.h[s["h"]].receive(progress(c, s))
OPS["nd.send_chunk"] = lambda c, s: c.h[s["h"]].send_chunk(s["offset"], c.data(s["data"]))
OPS["nd.receive_chunk"] = lambda c, s: c.h[s["h"]].receive_chunk(s["offset"], s["length"])
OPS["nd.reboot"] = lambda c, s: c.h[s["h"]].reboot()
OPS["nd.set_time_limit"] = lambda c, s: c.h[s["h"]].set_time_limit(s["limit"])
OPS["nd.wipe_current_game"] = lambda c, s: c.h[s["h"]].wipe_current_game()
OPS["nd.peek"] = lambda c, s: c.h[s["h"]].peek(s["addr"], PEEK[s["type"]])
OPS["nd.poke"] = lambda c, s: c.h[s["h"]].poke(s["addr"], PEEK[s["type"]], s["data"])


@op("nd.open")
def _(c, s):
    cm = c.h[s["h"]].connection()
    cm.__enter__()
    c.h.setdefault("__open", []).append(cm)


@op("nd.close")
def _(c, s):
    c.h["__open"].pop().__exit__(None, None, None)


@op("nd.private")
def _(c, s):
    with c.h[s["h"]].connection():
        return getattr(c.h[s["h"]], "_NetDimm__" + s["name"])(*s.get("args", []))


# --- netdimm.message
OPS["pk.checksum_valid"] = lambda c, s: pk.checksum_valid(s["data"], s["seed"])
OPS["pk.checksum_stamp"] = lambda c, s: pk.checksum_stamp(s["data"], s["seed"])
for _n in ("read_scratch1_register", "read_scratch2_register", "read_send_status_register", "read_recv_status_register", "read_config_register", "receive_packet"):
    OPS["pk." + _n] = lambda c, s, f=getattr(pk, _n): f(c.h[s["h"]])
for _n in ("write_scratch1_register", "write_scratch2_register", "write_send_status_register", "write_recv_status_register"):
    OPS["pk." + _n] = lambda c, s, f=getattr(pk, _n): f(c.h[s["h"]], s["value"])
OPS["pk.send_packet"] = lambda c, s: pk.send_packet(c.h[s["h"]], blob(s["data"]))
OPS["pk.send_message"] = lambda c, s: pk.send_message(c.h[s["h"]], pk.Message(s["id"], blob(s["data"])), verbose=s.get("verbose", False))
OPS["pk.receive_message"] = lambda c, s: pk.receive_message(c.h[s["h"]], verbose=s.get("verbose", False))


@op("pk.set_state")
def _(c, s):
    pk.send_sequence, pk.recv_sequence = s["send_sequence"], s["recv_sequence"]


@op("pk.state")
def _(c, s):
    return {"send_sequence": pk.send_sequence, "recv_sequence": pk.recv_sequence,
            "pending": [[q, pk.pending_received_msgids[q], pk.pending_received_sizes[q], [[at, d] for at, d in sorted(parts.items())]]
                        for q, parts in sorted(pk.pending_received_chunks.items())]}


@op("constants")
def _(c, s):
    mod = {"netdimm.message": pk, "naomi.rom_patch": rp.NaomiSettingsPatcher, "naomi.rom": rom.NaomiRom, "arcadeutils.binary": BinaryDiff, "arcadeutils.filebytes": FileBytes}[s["of"]]
    return {k: v for k, v in sorted(vars(mod).items()) if k.isupper() and isinstance(v, (int, float))}


def run_case(case, tmp):
    c = Case(tmp)
    try:
        return c.run(case), c
    finally:
        c.close()
