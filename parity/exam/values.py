"""Values in the exam files, and how anything Python returns is written down. See README.md."""
import datetime
import enum
import hashlib
import json

SHORT = 512       # bytes longer than this are written as a length and a hash
LONG_LIST = 300   # so are longer lists
ASSETS = {}       # name -> bytes, filled by the runner


def xorshift(seed, n):
    x = (seed & 0xFFFFFFFF) or 1
    out = bytearray(n)
    for i in range(n):
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        out[i] = x & 0xFF
    return bytes(out)


_cache = {}


def blob(value):
    """The bytes meant by {"b": "hex"} or {"b": [segment, ...]}."""
    spec = value["b"]
    if isinstance(spec, str):
        return bytes.fromhex(spec)
    key = json.dumps(spec, sort_keys=True)
    if key not in _cache:
        parts = []
        for seg in spec:
            if "hex" in seg:
                parts.append(bytes.fromhex(seg["hex"]))
            elif "fill" in seg:
                parts.append(bytes([seg["fill"]]) * seg["n"])
            elif "rand" in seg:
                parts.append(xorshift(seg["rand"], seg["n"]))
            elif "asset" in seg:
                parts.append(ASSETS[seg["asset"]])
            else:
                raise ValueError(seg)
        if len(_cache) > 40:
            _cache.clear()
        _cache[key] = b"".join(parts)
    return _cache[key]


def b(data):
    """Write input bytes, always in full."""
    return {"b": bytes(data).hex()}


def compact(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False)


def shrink(value):
    """The short form of a written value. The comparer applies it to both sides."""
    if isinstance(value, dict):
        if set(value) == {"b"} and isinstance(value["b"], str) and len(value["b"]) > 2 * SHORT:
            raw = bytes.fromhex(value["b"])
            return {"len": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}
        return {k: shrink(v) for k, v in value.items()}
    if isinstance(value, list):
        value = [shrink(v) for v in value]
        if len(value) > LONG_LIST:
            return {"items": len(value), "sha256": hashlib.sha256(compact(value).encode("utf-8", "surrogatepass")).hexdigest(),
                    "first": value[:3], "last": value[-3:]}
    return value


def out(value):
    """Write down anything the original returns."""
    if value is None or isinstance(value, (bool, int, str)):
        return value
    if isinstance(value, float):
        return {"float": repr(value)}
    if isinstance(value, (bytes, bytearray)):
        if len(value) > SHORT:
            return {"len": len(value), "sha256": hashlib.sha256(value).hexdigest()}
        return {"b": bytes(value).hex()}
    if isinstance(value, enum.Enum):
        return value.name
    if isinstance(value, datetime.date):
        return [value.year, value.month, value.day]
    if isinstance(value, (list, tuple)):
        return [out(v) for v in value]
    if isinstance(value, dict):
        # Order matters and keys are not always text, so a dictionary is a list of pairs.
        return [[out(k), out(v)] for k, v in value.items()]
    name = type(value).__name__
    if name == "NaomiExecutable":
        return {"entrypoint": value.entrypoint, "sections": [[s.offset, s.length, s.load_address] for s in value.sections]}
    if name == "NaomiEEPROMDefaults":
        return {k: out(v) for k, v in vars(value).items()}
    if name == "NaomiSettingsInfo":
        return {"debug": value.enable_debugging, "date": [value.date.year, value.date.month, value.date.day]}
    if name == "NetDimmInfo":
        return {k: out(v) for k, v in vars(value).items()}
    if name == "Message":
        return {"id": value.id, "data": out(value.data)}
    if name == "Setting":
        return {"name": value.name, "order": value.order, "size": value.size.name, "length": value.length,
                "read_only": out(value.read_only), "values": out(value.values), "current": value.current, "default": out(value.default)}
    if name == "ReadOnlyCondition":
        return {"name": value.name, "values": out(value.values), "negate": value.negate}
    if name == "DefaultConditionGroup":
        return [[c.name, out(c.values), c.negate, c.default] for c in value.conditions]
    if name == "SettingsConfig":
        return {"filename": value.filename, "settings": [out(s) for s in value.settings]}
    if name == "Settings":
        return {"filename": value.filename, "type": value.type, "endian": value.endian, "settings": [out(s) for s in value.settings]}
    if name == "NaomiSettingsWrapper":
        return {"serial": out(value.serial), "system": out(value.system), "game": out(value.game)}
    raise TypeError(f"no written form for {type(value)}")
