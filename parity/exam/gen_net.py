"""Cases for netdimm.netdimm and netdimm.message.

A pretend cabinet answers the original while cases are made; its answers are written into the case as a
fixed script, so a port needs no copy of these classes."""
import struct
import zlib

from gen_rom import seg
from values import b

BIG = 0x8000
SHORT_WAIT = 2.2   # just past the 2 second limits in message.py


def pkt(pid, flags, data=b"", length=None):
    return struct.pack("<I", pid << 24 | flags << 16 | (len(data) if length is None else length)) + data


def send(data):
    return ["s", b(data)]


class Dimm:
    """Answers like a NetDIMM with firmware 3.17."""

    def __init__(self, **more):
        self.version, self.memory, self.dimm, self.crc, self.status, self.size, self.control = 0x0317, 512, 512, 0x12345678, 2, 0, 0
        self.blocks = 8192
        self.registers = {}
        self.__dict__.update(more)

    def __call__(self, pid, flags, data):
        if pid == 0x07 or pid == 0x08:
            return [send(pkt(pid, 0, struct.pack("<I", data[0] | 0xABCD00)))]
        if pid == 0x18:
            return [send(pkt(0x18, 0, struct.pack("<HHHHI", 12, self.version, self.memory, self.dimm, self.crc)))]
        if pid == 0x16:
            return [send(pkt(0x10, 0, struct.pack("<II", 1, self.control)))]
        if pid == 0x05:
            addr, size = struct.unpack("<II", data)
            return self.download(addr, size)
        if pid == 0x10:
            addr, kind = struct.unpack("<II", data)
            return [send(pkt(0x10, 0, struct.pack("<II", 1, self.peek(addr, kind))))]
        if pid == 0x11:
            addr, kind, value = struct.unpack("<III", data)
            self.poke(addr, value)
        return []

    def peek(self, addr, kind):
        return self.registers.get(addr, addr ^ 0x5A5A5A5A)

    def poke(self, addr, value):
        self.registers[addr] = value

    def download(self, addr, size):
        if addr == 0xFFFEFFE0:
            body = struct.pack("<I", self.status)
        elif addr == 0xFFFF0004:
            body = struct.pack("<I", self.size)
        else:
            body = bytes((addr + i * 7 + (i >> 8)) & 0xFF for i in range(size))
        out = b"".join(pkt(4, 0x81 if at + self.blocks >= len(body) else 0x80, struct.pack("<IIH", n + 1, (addr + at) & 0xFFFFFFFF, 0) + body[at:at + self.blocks]) for n, at in enumerate(range(0, len(body), self.blocks)))
        return [send(out)]


def net(steps, *plans, **more):
    return {"net": [p if isinstance(p, dict) else {"model": p} for p in plans], "steps": steps, **more}


def new(**more):
    return {"op": "nd.new", "as": "n", "timeout": 3, **more}


N = {"h": "n"}
STATE = {"op": "nd.state", **N}


def cut(data, r, pieces):
    """One answer, arriving in pieces."""
    marks = sorted(r.randrange(len(data) + 1) for _ in range(pieces - 1))
    return [send(data[lo:hi]) for lo, hi in zip([0, *marks], [*marks, len(data)]) if hi > lo]


def fixed(*answers):
    """Answers the n-th packet that wants one with the n-th list of steps."""
    left = list(answers)

    def model(pid, flags, data):
        if pid in (0x01, 0x04, 0x0A, 0x11, 0x17, 0x19, 0x7F, 0x09):
            return []
        return left.pop(0) if left else []
    return model


def netdimm_cases(r, n):
    # Making one: the timeout comes from the argument, then the environment, then the target.
    for target in (None, "TARGET_UNKNOWN", "TARGET_CHIHIRO", "TARGET_NAOMI", "TARGET_TRIFORCE"):
        yield "new", net([new(target=target, timeout=None), STATE, {"op": "nd.repr", **N}])
    for v in ("", "0", "7", " 20 ", "x", "-1", "1.5", "1_0", " ", "٣", "0x10", "+5"):
        yield "new env", net([new(timeout=None, env={"NETDIMM_TIMEOUT_SECONDS": v}, target="TARGET_CHIHIRO"), STATE])
    yield "new env", net([new(timeout=9, version="VERSION_4_01", env={"NETDIMM_TIMEOUT_SECONDS": "7"}), STATE, {"op": "nd.repr", **N}])
    for env in ({"ALTERNATE_TIMEOUT_HANDLING": "1"}, {"ALTERNATE_TIMEOUT_HANDLING": ""}, {"ALTERNATE_TIMEOUT_HANDLING": "1", "DEFAULT_TIMEOUT_HANDLING": "1"}):
        yield "timeout handling", net([new(env=env), {"op": "nd.peek", **N, "addr": 0, "type": "TYPE_LONG"}], Dimm(), only_info=True)
    for t in (0, -1):
        yield "odd timeout", net([new(timeout=t), {"op": "nd.reboot", **N}, {"op": "nd.reboot", **N}], Dimm(), model_only=True)
    for size in (0, 1, 5, BIG - 1, BIG, BIG + 1, 2 * BIG, 2 * BIG + 3):
        d = seg(r, size)
        yield "crc", net([{"op": "nd.crc", "data": d}, {"op": "fb.new", "as": "f", "data": d}, {"op": "nd.crc", "data": {"h": "f"}}])
    # info
    for version in (0x0102, 0x0203, 0x0206, 0x0213, 0x0217, 0x0301, 0x0303, 0x0312, 0x0317, 0x0401, 0x0402, 0x0000, 0x0310, 0x1702, 0x040A, 0xFFFF, 0x0a01, 0x0020):
        yield "info version", net([new(version="VERSION_1_02"), {"op": "nd.info", **N}, STATE], Dimm(version=version))
    for status in (0, 1, 2, 3, 4, 5, 6, 0xFFFFFFFF, 0x102):
        for size, crc in ((0, 0), (0, 1), (1, 0), (0xFFFFFFFF, 0xFFFFFFFF)):
            yield "info status", net([new(), {"op": "nd.info", **N}, STATE], Dimm(status=status, size=size, crc=crc, memory=0xFFFF, dimm=0xFFFF, control=0xFFFFFFFF))
    # Every answer that can go wrong, and every way.
    info = pkt(0x18, 0, struct.pack("<HHHHI", 12, 0x0317, 512, 512, 7))
    reg = lambda v: pkt(4, 0x81, struct.pack("<IIH", 1, 0, 0) + struct.pack("<I", v))  # noqa: E731
    peek = pkt(0x10, 0, struct.pack("<II", 1, 99))
    good = [info, reg(2), reg(0), peek]
    calls = {"nd.info": (dict(op="nd.info", **N), good), "nd.peek": (dict(op="nd.peek", **N, addr=16, type="TYPE_LONG"), [peek]), "nd.send": (dict(op="nd.send", **N, data=b(b"12345678")), [pkt(7, 0, b"\1\0\0\0")]),
             "nd.receive_chunk": (dict(op="nd.receive_chunk", **N, offset=0, length=4), [reg(2)])}
    calls |= {name: (dict(op="nd.private", **N, name=name), [pkt(pid, 0, b"\x12\x34\x56\x78")]) for name, pid in (("get_host_mode", 7), ("get_dimm_mode", 8))}
    for name, (call, answers) in calls.items():
        for at, whole in enumerate(answers):
            head, body = whole[:4], whole[4:]
            wrong = {
                "other id": [send(bytes([head[0], head[1], head[2], 0x55]) + body)], "short": [send(pkt(head[3], head[2], body[:-1]))], "long": [send(pkt(head[3], head[2], body + b"\0"))], "empty": [send(pkt(head[3], head[2]))],
                "header only": [send(head)], "body missing": [send(whole[:-1])], "nothing": [], "closed": [["eof"]], "closed in header": [send(whole[:2]), ["eof"]], "closed in body": [send(whole[:6]), ["eof"]], "reset": [["rst"]], "reset in body": [send(whole[:5]), ["rst"]],
                "bytes one at a time": [send(whole[i:i + 1]) for i in range(len(whole))], "late": [["t", 1.0], send(whole)], "too late": [["t", 3.5], send(whole)], "flags zero": [send(pkt(head[3], 0, body)), ["eof"]], "extra after": [send(whole + b"\xff\xff\xff\xff")], "length says more": [send(pkt(head[3], head[2], body, 0xFFFF))],
            }
            for kind, steps in wrong.items():
                script = [[send(a)] for a in answers]
                script[at] = steps
                # Closing with bytes unread makes real TCP reset, which can lose what was sent last.
                more = {"model_only": True} if kind in ("extra after", "length says more") else {}
                yield f"{name} {kind}", net([new(), call, STATE, {"op": "nd.reboot", **N}], fixed(*script), Dimm(), **more)
    # Ten seconds is the most one read may take, even when bytes keep coming.
    for gap, count in ((2.0, 4), (2.6, 4), (2.6, 5), (1.0, 12)):
        script = [send(peek[:1])]
        for i in range(1, count):
            script += [["t", gap], send(peek[i:i + 1] if i < count - 1 else peek[i:])]
        yield "slow drip", net([new(), {"op": "nd.peek", **N, "addr": 0, "type": "TYPE_LONG"}], fixed(script))
    # Connecting
    for how in ("refused", "timeout"):
        yield "connect " + how, net([new(), {"op": "nd.reboot", **N}, STATE, {"op": "nd.reboot", **N}, {"op": "nd.peek", **N, "addr": 0, "type": "TYPE_LONG"}, {"op": "nd.info", **N}], {"connect": how}, Dimm(), model_only=how == "timeout")
        yield "connect " + how, net([new(), {"op": "nd.open", **N}, {"op": "nd.wipe_current_game", **N}], {"connect": how}, Dimm(), model_only=how == "timeout")
    yield "one connection", net([new(), {"op": "nd.open", **N}, {"op": "nd.info", **N}, {"op": "nd.peek", **N, "addr": 8, "type": "TYPE_LONG"}, {"op": "nd.reboot", **N}, {"op": "nd.close", **N}, {"op": "nd.reboot", **N}], Dimm(), Dimm())
    yield "error inside one connection", net([new(), {"op": "nd.open", **N}, {"op": "nd.peek", **N, "addr": 1, "type": "TYPE_LONG"}, {"op": "nd.peek", **N, "addr": 4, "type": "TYPE_LONG"}, {"op": "nd.close", **N}], Dimm())
    # peek and poke
    for kind in ("TYPE_BYTE", "TYPE_SHORT", "TYPE_LONG"):
        for addr in (0, 1, 2, 3, 4, 0xFFFFFFFF, 0xFFFFFFFC, 2**32, -4, -1):
            yield "peek poke", net([new(), {"op": "nd.peek", **N, "addr": addr, "type": kind}, {"op": "nd.poke", **N, "addr": addr, "type": kind, "data": 0x1234}], Dimm(), Dimm())
        for v in (-1, 0, 255, 256, 0xFFFFFFFF, 2**32):
            yield "poke value", net([new(), {"op": "nd.poke", **N, "addr": 0, "type": kind, "data": v}], Dimm())
    for v in (0, 1, 9, 10, 0xFFFFFFFF, 2**32, -1):
        yield "time limit", net([new(), {"op": "nd.set_time_limit", **N, "limit": v}], Dimm())
    yield "small calls", net([new(), {"op": "nd.reboot", **N}, {"op": "nd.wipe_current_game", **N}, {"op": "nd.wipe_current_game", **N}], Dimm(), Dimm(), Dimm())
    for name, args in (("set_host_mode", [1]), ("set_host_mode", [0x1FF]), ("get_host_mode", []), ("set_dimm_mode", [5]), ("get_dimm_mode", []), ("close", []), ("restart", []), ("startup", []), ("host_control_read", []), ("exchange_host_mode", [0x1F0, 0x10F]), ("exchange_dimm_mode", [-1, -2]), ("disable_crc_check", []), ("enable_crc_check", []),
                       ("get_crc_information", []), ("get_game_size", []), ("set_information", [-1, 5]), ("set_information", [2**33 + 1, 2**32]), ("set_time_limit", [3])):
        yield "private " + name, net([new(), {"op": "nd.private", **N, "name": name, "args": args}], Dimm(control=77))
    # Sending a game
    for size in (0, 1, 7, 8, 9, 16, BIG - 8, BIG - 1, BIG, BIG + 1, BIG + 8, 2 * BIG, 2 * BIG + 16, 3 * BIG + 5):
        d = seg(r, size)
        key = b(r.randbytes(8))
        head = [new(log="newline"), {"op": "fb.new", "as": "f", "data": d}]
        yield "send", net([*head, {"op": "nd.send", **N, "data": d, "progress": True}, {"op": "nd.send", **N, "data": {"h": "f"}, "disable_crc_check": True, "disable_now_loading": True}], Dimm(), Dimm())
        yield "send key", net([*head, {"op": "nd.send", **N, "data": d, "key": key, "progress": True}, {"op": "nd.send", **N, "data": {"h": "f"}, "key": key}], Dimm(), Dimm())
        for off in (0, 0x1234, 0xFFFFFFF0, -1):
            yield "send chunk", net([*head, {"op": "nd.send_chunk", **N, "offset": off, "data": d}, {"op": "nd.send_chunk", **N, "offset": off, "data": {"h": "f"}}], Dimm(), Dimm())
    for key in (b"", b"1234567", b"123456789", bytes(8), b"\1" * 8, b"\x01\x23\x45\x67\x89\xab\xcd\xef", b"\x00\x22\x44\x66\x88\xaa\xcc\xee"):
        yield "key", net([new(log="end"), {"op": "nd.send", **N, "data": seg(r, 24), "key": b(key)}, STATE], Dimm())
    edited = [new(), {"op": "fb.new", "as": "f", "data": seg(r, 2 * BIG)}, {"op": "fb.set", "h": "f", "i": BIG, "value": 1}, {"op": "fb.append", "h": "f", "data": b(r.randbytes(40))}]
    yield "send changed file", net([*edited, {"op": "nd.crc", "data": {"h": "f"}}, {"op": "nd.send", **N, "data": {"h": "f"}, "progress": True}], Dimm())
    for stop in (1, 2, 3):
        yield "callback fails", net([new(), {"op": "nd.send", **N, "data": seg(r, 100), "progress": stop}, {"op": "nd.reboot", **N}], Dimm(), Dimm())
    for after in (0, 4, 12, 100, 40000):
        yield "send breaks", net([new(), {"op": "nd.send", **N, "data": seg(r, 3 * BIG)}, STATE, {"op": "nd.reboot", **N}], {"model": Dimm(), "steps": [["sendfail", after]]}, Dimm(), model_only=True)
    for most in (3, 100, 20000):
        yield "send takes less", net([new(), {"op": "nd.send_chunk", **N, "offset": 0, "data": seg(r, BIG)}, {"op": "nd.poke", **N, "addr": 0, "type": "TYPE_LONG", "data": 1}], {"steps": [["sendmax", most]]}, {"steps": [["sendmax", most]]}, model_only=True)
    # Reading a game back
    for size in (0, 1, 8191, 8192, 8193, BIG, BIG + 1, 2 * BIG + 77):
        for status in (2, 5, 3, 0):
            if size < 9000 or status == 2:
                yield "receive", net([new(log="newline"), {"op": "nd.receive", **N, "progress": True}], Dimm(size=size, status=status, crc=1))
        yield "receive chunk", net([new(), {"op": "nd.receive_chunk", **N, "offset": r.choice([0, 0x100, 0xFFFF0000]), "length": size}], Dimm())
    yield "receive chunk", net([new(), {"op": "nd.receive_chunk", **N, "offset": 0, "length": -5}, {"op": "nd.receive_chunk", **N, "offset": -5, "length": 5}, {"op": "nd.receive_chunk", **N, "offset": 2**32 - 4, "length": 2**32}], Dimm(), Dimm(), Dimm())
    part = lambda data, last: pkt(4, 0x81 if last else 0x80, struct.pack("<IIH", 9, 9, 9) + data)  # noqa: E731
    for kind, first, second in (("too much", part(b"A" * 20, True), b""), ("too little", part(b"A" * 3, True), part(b"B" * 5, True)), ("many parts", part(b"A", False) + part(b"B", False) + part(b"CDEFGH", True), b""), ("empty part", part(b"A", False) + part(b"", True), b""), ("wrong id later", part(b"A", False) + pkt(5, 0x81, bytes(20)), b""),
                                ("bottom bit", pkt(4, 0x01, bytes(10) + b"ABCDEFGH"), b""), ("other flags", pkt(4, 0xFE, bytes(10) + b"ABCD") + pkt(4, 0xFF, bytes(10) + b"EFGH"), b"")):
        yield "receive chunk " + kind, net([new(), {"op": "nd.receive_chunk", **N, "offset": 0, "length": 8}, {"op": "nd.reboot", **N}], fixed([send(first)], [send(second)] if second else []), Dimm())
    yield "receive quietly", net([new(), {"op": "nd.receive", **N}], Dimm(size=50000, status=5))
    yield "log fails", net([new(log="fail"), {"op": "nd.send", **N, "data": seg(r, 10)}, {"op": "nd.reboot", **N}], Dimm(), Dimm())
    # Several answers in one piece, or one answer in several.
    for _ in range(n):
        dimm = Dimm(version=r.choice([0x0317, 0x0401, r.randrange(65536)]), status=r.randrange(7), size=r.choice([0, r.randrange(1, 40000)]), crc=r.randrange(2**32), memory=r.randrange(65536), dimm=r.randrange(65536), control=r.randrange(2**32), blocks=r.choice([1000, 8192, 65525]))

        def split(pid, flags, data, dimm=dimm):
            steps = dimm(pid, flags, data)
            return cut(bytes.fromhex(steps[0][1]["b"]), r, r.randrange(1, 5)) if steps else []
        steps = [new(target=r.choice([None, "TARGET_NAOMI"]))]
        plans = []
        for _ in range(r.randrange(1, 4)):
            steps.append(r.choice([{"op": "nd.info", **N}, {"op": "nd.receive", **N, "progress": True}, {"op": "nd.receive_chunk", **N, "offset": r.randrange(2**32), "length": r.randrange(20000)}, {"op": "nd.peek", **N, "addr": r.randrange(2**32), "type": r.choice(["TYPE_BYTE", "TYPE_SHORT", "TYPE_LONG"])},
                                   {"op": "nd.send", **N, "data": seg(r, 8 * r.randrange(5000)), "key": r.choice([None, b(r.randbytes(8))]), "disable_crc_check": r.random() < .5, "disable_now_loading": r.random() < .5, "progress": True}]))
            plans.append(split)
        yield "random", net([*steps, STATE], *plans)
    # The ten seconds count from the start of the header, and again from the start of the body.
    for gap in (2.4, 2.6):
        yield "slow body", net([new(), {"op": "nd.peek", **N, "addr": 0, "type": "TYPE_LONG"}], fixed([send(peek[:4]), *[x for i in range(4, 8) for x in (["t", gap], send(peek[i:i + 1]))], ["t", 0.4], send(peek[8:])]))


# --- message.py --------------------------------------------------------------------------------------------

DATA, SEND, RECV, CONFIG, S1, S2 = 0xC0DE10, 0xC0DE20, 0xC0DE30, 0xC0DE40, 0xC0DE50, 0xC0DE60


def stamp(v, seed):
    return ((~((v & 255) + (v >> 8 & 255) + (v >> 16 & 255) + seed)) & 255) << 24 | v & 0xFFFFFF


class Target(Dimm):
    """The other end of message.py: a NAOMI program using libnaomi's packet registers."""

    def __init__(self, queue=(), config=1, faults=None, **more):
        super().__init__(**more)
        self.queue, self.config, self.faults = list(queue), config, faults
        self.at = 0            # how much of the packet on offer was read
        self.taking = None     # the packet being received
        self.got = 0
        self.packets = []

    def __call__(self, pid, flags, data):
        steps = super().__call__(pid, flags, data)
        if pid == 0x10 and self.faults:
            extra = self.faults(struct.unpack("<II", data)[0])
            if extra is not None:
                return extra
        return steps

    def peek(self, addr, kind):
        if addr == CONFIG:
            return stamp(self.config, 19)
        if addr == SEND:
            return stamp(len(self.queue[0]) << 12 | self.at if self.queue else 0, 3)
        if addr == RECV:
            return stamp(len(self.taking) << 12 | self.got if self.taking is not None else 0, 7)
        if addr == DATA:
            if not self.queue or self.at >= len(self.queue[0]):
                return 0
            v = (self.at // 3 + 1 & 0xFF) << 24 | int.from_bytes(self.queue[0][self.at:self.at + 3].ljust(3, b"\0"), "big")
            self.at += 3
            return v
        return self.registers.get(addr, 0)

    def poke(self, addr, value):
        if addr == SEND:
            size, at = value >> 12 & 0xFFF, value & 0xFFF
            if self.queue and size == 0 and at == len(self.queue[0]):
                self.queue.pop(0)
                self.at = 0
            else:
                self.at = at // 3 * 3
        elif addr == RECV:
            size = value >> 12 & 0xFFF
            self.taking, self.got = (bytearray(size) if size else None), 0
        elif addr == DATA and self.taking is not None:
            at = ((value >> 24) - 1) * 3
            chunk = (value & 0xFFFFFF).to_bytes(3, "big")[:max(0, len(self.taking) - at)]
            self.taking[at:at + len(chunk)] = chunk
            self.got = at + len(chunk)
            if self.got >= len(self.taking):
                self.packets.append(bytes(self.taking))
                self.taking, self.got = None, 0
        else:
            self.registers[addr] = value


def frames(msgid, seq, data, packed=False, total=None):
    if packed:
        data, msgid = struct.pack("<I", len(data)) + zlib.compress(data), msgid | 0x8000
    size = len(data) if total is None else total
    return [struct.pack("<HHHH", msgid, seq, size, at) + data[at:at + 751] for at in range(0, max(1, len(data)), 751)]


def values_then(values, addr, good=None):
    """Answers reads of one register with these values, each after a wait."""
    left = list(values)

    def fault(a):
        if a != addr or not left:
            return None
        wait, v = left.pop(0)
        return [*([["t", wait]] if wait else []), send(pkt(0x10, 0, struct.pack("<II", 1, v)))]
    return fault


def message_cases(r, n):
    yield "constants", net([{"op": "constants", "of": "netdimm.message"}])
    for v in (0, 1, 0xFFFFFF, 0xFC000000, 0xFFFFFFFF, 0xF8000000, 2**32, -1, 0x12345678, *[r.randrange(2**32) for _ in range(10)]):
        for seed in (3, 7, 19, 0, 300, -5):
            yield "checksum", net([{"op": "pk.checksum_valid", "data": v, "seed": seed}, {"op": "pk.checksum_stamp", "data": v, "seed": seed}, {"op": "pk.checksum_valid", "data": stamp(v, seed), "seed": seed}])
    go = new(timeout=5)
    yield "scratch", net([go, *[s for i in (1, 2) for s in ({"op": f"pk.write_scratch{i}_register", **N, "value": 0xDEADBEEF * i & 0xFFFFFFFF}, {"op": f"pk.read_scratch{i}_register", **N}, {"op": f"pk.write_scratch{i}_register", **N, "value": 2**32}, {"op": f"pk.write_scratch{i}_register", **N, "value": -1})]], *[Target(registers={S1: 5, S2: 6}) for _ in range(8)])
    regs = (("send_status", SEND, 3), ("recv_status", RECV, 7), ("config", CONFIG, 19))
    ones = 0xFFFFFFFF
    for name, addr, seed in regs:
        read = {"op": f"pk.read_{name}_register", **N}
        ok = stamp(0x123456, seed)
        for kind, vals in (("good", [(0, ok)]), ("zeros first", [(0, 0)] * 5 + [(0, ok)]), ("ones first", [(0, ones)] * 5 + [(0, ok)]), ("bad sum first", [(0, ok ^ 1)] * 3 + [(0, ok)]), ("zeros past the limit", [(0, 0), (SHORT_WAIT, 0), (0, 0), (0, ok)]), ("ones past the limit", [(0, ones), (SHORT_WAIT, ones), (0, ok)]),
                           ("bad sum past the limit", [(0, ok ^ 1), (SHORT_WAIT, ok ^ 1), (0, ok)]), ("good past the limit", [(SHORT_WAIT, ok)]), ("ones then zeros past the limit", [(SHORT_WAIT, 0), (0, ones), (0, ok)]), ("zeros for ever", [(0, 0)] * 30 + [(6, 0)])):
            yield f"{name} {kind}", net([go, read], Target(faults=values_then(vals, addr)))
        if name != "config":
            for v in (0, 1, 0xFFF000, 0xFFFFFFFF, 2**32 + 5, -1):
                yield f"write {name}", net([go, {"op": f"pk.write_{name}_register", **N, "value": v}], Target())
    # Packets
    take = {"op": "pk.receive_packet", **N}
    for size in (0, 1, 2, 3, 4, 5, 6, 7, 755, 756, 757, 758, 759):
        yield "receive packet", net([go, take, take], Target([r.randbytes(size)] if size else []), Target())
    for size in (760, 765, 768, 4095):
        # Too long for one-byte positions: the end can never arrive, so the target gives up.
        lost = Target([r.randbytes(size)])
        count = [0]

        def fault(a, count=count):
            count[0] += 1
            return [["eof"]] if count[0] > 600 else None
        lost.faults = fault
        yield "receive packet too long", net([go, take], lost)
    for at in (1, 3, 5, 11):
        t = Target([r.randbytes(12)])
        t.at = at
        yield "receive packet part done", net([go, take], t)
    yield "receive packet no status", net([go, take], Target([b"abc"], faults=values_then([(SHORT_WAIT, 1)], SEND)))
    # All ones has a good checksum for this one register, so a dead bus reads as a packet of 4095 bytes that
    # never comes. The original would ask for ever; here the target hangs up after a while.
    dead, asked = values_then([(0, ones), (SHORT_WAIT, ones)], SEND), [0]

    def silent(a):
        asked[0] += 1
        return [["eof"]] if asked[0] > 60 else dead(a) or [send(pkt(0x10, 0, struct.pack("<II", 1, ones)))]
    yield "receive packet dead bus", net([go, take], Target(faults=silent))
    broken = [{"op": "nd.reboot", **N}]
    for i, call in enumerate(["read_scratch1_register", "read_scratch2_register", "write_scratch1_register", "write_scratch2_register", "read_send_status_register", "write_send_status_register", "read_recv_status_register", "write_recv_status_register", "read_config_register", "receive_packet"]):
        yield "after a refused connection", net([go, *broken, {"op": "pk." + call, **N, **({"value": i} if "write" in call else {})}], {"connect": "refused"})
        yield "hangs up", net([go, {"op": "pk." + call, **N, **({"value": i} if "write" in call else {})}], fixed([["eof"]]))
    data = r.randbytes(30)
    chunk = [(i // 3 + 1) << 24 | int.from_bytes(data[i:i + 3], "big") for i in range(0, 30, 3)]
    orders = {"backwards": chunk[::-1], "twice": [c for c in chunk for _ in (0, 1)], "gap": chunk[:4] + chunk[5:] + [0] * 11 + [chunk[4]], "empty reads": [0, ones, 0] + chunk, "ten empty": [0] * 10 + chunk, "eleven empty": [0] * 11 + chunk, "empty at end": chunk[:-1] + [ones] * 23 + chunk[-1:], "past the end": [0x0B010203, 0xFE010203] + chunk,
              "changed later": [chunk[0] ^ 0xFFFF, *chunk], "shuffled": r.sample(chunk, len(chunk)), "reset by empties": chunk[:2] + [0] * 6 + chunk[2:5] + [0] * 6 + chunk[5:]}
    for kind, seq in orders.items():
        yield "receive packet " + kind, net([go, take], Target([data], faults=values_then([(0, c) for c in seq], DATA)))
    for size in (0, 1, 2, 3, 4, 751, 758, 759, 760):
        plans = [Target()]
        if size == 0:
            plans = [Target(faults=values_then([(0, stamp(0, 7))] * 3 + [(SHORT_WAIT, stamp(0, 7))], RECV))]
        yield "send packet", net([go, {"op": "pk.send_packet", **N, "data": b(r.randbytes(size))}], *plans)
    ten = b(r.randbytes(10))
    put = {"op": "pk.send_packet", **N, "data": ten}
    st = lambda size, at=0: stamp(size << 12 | at, 7)  # noqa: E731
    for kind, vals in {"old transfer": [(0, st(5, 3)), (0, 0), (0, st(0)), (0, st(10)), (0, st(0))], "old transfer same length": [(0, st(10)), (0, st(0)), (0, st(10)), (0, st(0))], "other length answers": [(0, st(0)), (0, st(9)), (0, st(0)), (0, st(10)), (0, st(0))],
                       "resend from 3": [(0, st(0)), (0, st(10)), (0, st(10, 3)), (0, st(0))], "resend from 4": [(0, st(0)), (0, st(10)), (0, st(10, 4)), (0, st(0))], "resend from 0": [(0, st(0)), (0, st(10)), (0, st(10, 0)), (0, st(0))], "waits at end": [(0, st(0)), (0, st(10)), (0, st(10, 10)), (0, st(10, 10)), (0, st(0))], "past end": [(0, st(0)), (0, st(10)), (0, st(10, 99)), (0, st(0))],
                       "length changes": [(0, st(0)), (0, st(10)), (0, st(9, 3))], "length zero not done": [(0, st(0)), (0, st(10)), (0, st(0, 3))], "never ready": [(0, st(0))] * 4 + [(SHORT_WAIT, st(0))], "status lost": [(SHORT_WAIT, ones)], "status lost at end": [(0, st(0)), (0, st(10)), (SHORT_WAIT, ones)], "always busy": [(0, st(5))] * 3 + [(SHORT_WAIT, st(5))]}.items():
        yield "send packet " + kind, net([go, put], Target(faults=values_then(vals, RECV)))
    # Whole messages
    state = {"op": "pk.state"}
    get = {"op": "pk.receive_message", **N, "verbose": True}
    say = lambda i, d, **m: {"op": "pk.send_message", **N, "id": i, "data": b(d), "verbose": True, **m}  # noqa: E731
    for config in (0, 1, 2, 3, 0xFFFFFC, 0xFFFFFF):
        yield "config", net([go, say(5, b"hello"), get, state], *[Target(config=config) for _ in range(8)])
    yield "config lost", net([go, say(5, b"x"), get, state], *[Target(faults=values_then([(SHORT_WAIT, ones)], CONFIG)) for _ in range(2)])
    for size in (0, 1, 750, 751, 752, 1502, 1503, 3000):
        t = Target()
        yield "send message", net([go, say(5, r.randbytes(size)), state], *[t] * 8)
    for i in (0, 0x7FFE, 0x7FFF, 0x8000, 0x8001, 0xFFFF, 0x12345, -1):
        t = Target()
        yield "send message id", net([go, say(i, b"abc"), say(i, b""), state], *[t] * 8)
    for q in (0, 1, 0xFFFE, 0xFFFF):
        t = Target()
        yield "send sequence", net([go, {"op": "pk.set_state", "send_sequence": q, "recv_sequence": -1}, say(1, b"a"), state, say(2, b""), state, say(3, b"c"), state], *[t] * 12)
    for size in (0, 5, 1000):
        yield "send message fails", net([go, say(5, bytes(size)), state], *[Target(faults=values_then([(SHORT_WAIT, ones)], RECV)) for _ in range(4)])
    for size, config in ((0, 1), (900, 1), (900, 3)):
        t = Target(config=config)
        yield "quietly", net([go, say(5, bytes(size), verbose=False), state], *[t] * 8, zlib=config == 3)
        yield "quietly fails", net([go, say(5, bytes(size), verbose=False), state], *[Target(faults=values_then([(SHORT_WAIT, ones)], RECV)) for _ in range(4)])
        yield "quietly", net([go, {**get, "verbose": False}, {**get, "verbose": False}], *[Target(frames(3, 1, bytes(size)))] * 9)
    for d in (b"\0" * 13, b"\0" * 12, b"\0" * 20, b"abc" * 9, bytes(5000), b"NAOMI cabinet " * 200, r.randbytes(100), r.randbytes(900), b"a"):
        t = Target(config=3)
        yield "send compressed", net([go, say(9, d), state], *[t] * 8, zlib=True)

    def talk(kind, queue, gets, config=1, before=(), **more):
        t = Target([p for q in queue for p in q], config=config)
        return kind, net([go, *before, *[s for _ in range(gets) for s in (get, state)]], *[t] * 60, **more)
    f = frames
    for size in (0, 1, 750, 751, 752, 1502, 2000):
        yield talk("receive message", [f(7, 1, r.randbytes(size))], 2)
    d = [r.randbytes(k) for k in (10, 1600, 20, 5)]
    three = f(8, 5, d[1])
    yield talk("in order", [f(7, 4, d[0]), three, f(9, 6, d[2])], 4)
    yield talk("parts backwards", [three[::-1], f(9, 6, d[2])], 3)
    yield talk("parts twice", [[p for p in three for _ in (0, 1)]], 2)
    yield talk("part of an old one first", [three[1:], f(9, 6, d[2]), f(9, 7, d[0])], 4)
    yield talk("part missing", [three[:2]], 3)
    yield talk("mixed", [[three[0], *f(9, 6, d[2]), three[2], three[1]]], 3)
    yield talk("wraps past ffff", [f(1, 0xFFFE, d[0]), f(2, 0xFFFF, d[2]), f(3, 1, d[3]), f(4, 2, d[0])], 6)
    yield talk("wraps to zero", [f(1, 0xFFFF, d[0]), f(2, 0, d[2]), f(3, 1, d[3])], 5)
    yield talk("target restarts", [f(1, 50, d[0]), f(2, 1, d[2]), f(3, 2, d[3])], 5)
    wait_for = lambda q: [{"op": "pk.set_state", "send_sequence": 1, "recv_sequence": q}]  # noqa: E731
    yield talk("target restarts while waiting", [f(1, 50, d[0]), f(2, 1, d[1]), f(3, 2, d[3])], 5, before=wait_for(50))
    yield talk("wraps while waiting", [f(1, 0xFFFE, d[0]), f(2, 0xFFFF, d[2]), f(3, 1, d[3]), f(4, 2, d[0])], 6, before=wait_for(0xFFFE))
    yield talk("later one while waiting", [f(1, 50, d[0]), f(2, 52, d[2])], 4, before=wait_for(50))
    yield talk("only part of ffff", [f(3, 0xFFFF, d[1])[:1]], 2)
    yield talk("skips one", [f(1, 5, d[0]), f(2, 7, d[2])], 4)
    yield talk("old ffff in part", [three[:1] and [struct.pack("<HHHH", 3, 0xFFFF, 1600, 0) + d[1][:751]], f(2, 1, d[2])], 4)
    yield talk("same number again", [f(1, 5, d[0]), f(2, 5, d[2])], 4)
    yield talk("already waiting for one", [f(1, 5, d[0])], 2, before=[{"op": "pk.set_state", "send_sequence": 1, "recv_sequence": 5}])
    yield talk("waiting for zero", [f(1, 1, d[0])], 2, before=[{"op": "pk.set_state", "send_sequence": 1, "recv_sequence": 0}])
    yield talk("waiting for one", [f(1, 9, d[0])], 2, before=[{"op": "pk.set_state", "send_sequence": 1, "recv_sequence": 1}])
    for size in range(1, 9):
        yield talk("dud", [[bytes(range(size))]], 2)
    yield talk("odd position", [[struct.pack("<HHHH", 1, 1, 10, 5) + b"12345", struct.pack("<HHHH", 1, 1, 10, 0) + b"1234567890"]], 2)
    yield talk("length lies short", [[struct.pack("<HHHH", 1, 1, 3, 0) + b"1234567890"]], 2)
    yield talk("length lies long", [[struct.pack("<HHHH", 1, 1, 100, 0) + b"1234567890"]], 2)
    yield talk("no length but data", [[struct.pack("<HHHH", 1, 1, 0, 0) + b"1234567890"]], 2)
    yield talk("id changes", [[struct.pack("<HHHH", 1, 1, 800, 0) + bytes(751), struct.pack("<HHHH", 2, 1, 900, 751) + bytes(49)]], 2)
    for config in (1, 3):
        yield talk("compressed", [f(7, 1, b"hello " * 300, packed=True), f(7, 2, b"", packed=True), f(7, 3, b"plain")], 4, config=config)
        yield talk("compressed short", [[struct.pack("<HHHH", 0x8001, 1, 3, 0) + b"123"]], 2, config=config)
        yield talk("compressed empty", [[struct.pack("<HHHH", 0x8001, 1, 0, 0)]], 2, config=config)
        yield talk("compressed four", [[struct.pack("<HHHH", 0x8001, 1, 4, 0) + bytes(4)]], 2, config=config)
        yield talk("compressed garbage", [[struct.pack("<HHHH", 0x8001, 1, 9, 0) + bytes(9)]], 2, config=config)
        z = struct.pack("<I", 9) + zlib.compress(b"12345678")
        yield talk("compressed wrong length", [[struct.pack("<HHHH", 0x8001, 1, len(z), 0) + z]], 2, config=config)
        z = struct.pack("<I", 8) + zlib.compress(b"12345678") + b"tail"
        yield talk("compressed with tail", [[struct.pack("<HHHH", 0x8001, 1, len(z), 0) + z]], 2, config=config)
        yield talk("compressed cut", [[struct.pack("<HHHH", 0x8001, 1, len(z) - 8, 0) + z[:-8]]], 2, config=config)
    # A message with a missing part is given up after three seconds of asking.
    t = Target(three[:1])
    slow = Target(faults=values_then([(3.2, stamp(1, 19))], CONFIG))
    yield "given up", net([go, {"op": "pk.set_state", "send_sequence": 1, "recv_sequence": 5}, get, state, get, state], t, t, t, slow, Target())
    for _ in range(n):
        config = r.choice([1, 3])
        q, parts = r.choice([1, 2, 77, 0xFFFD]), []
        for _ in range(r.randrange(1, 5)):
            parts += frames(r.randrange(0x8000), q, r.randbytes(r.choice([0, 5, 751, 900])) if r.random() < .6 else b"text" * r.randrange(400), packed=config == 3 and r.random() < .5)
            q = q % 0xFFFF + 1
        k = r.random()
        if k < .25:
            r.shuffle(parts)
        elif k < .4:
            del parts[r.randrange(len(parts))]
        elif k < .5:
            parts.insert(r.randrange(len(parts) + 1), r.choice(parts))
        t = Target(parts, config=config)
        chance = r.choice([0, 0, .03])

        def fault(a, chance=chance):
            if r.random() < chance and a != DATA:
                return [send(pkt(0x10, 0, struct.pack("<II", 1, r.choice([0, ones, 0x01020304]))))]
            if r.random() < chance:
                return [send(pkt(0x10, 0, struct.pack("<II", 1, r.choice([0, ones]))))]
            return None
        t.faults = fault
        steps = [go]
        for _ in range(r.randrange(2, 6)):
            steps += [get, state]
        if r.random() < .5:
            steps.insert(3, say(r.randrange(65536), r.randbytes(r.randrange(1000))))
        yield "random", net(steps, *[t] * 90, zlib=config == 3)
    # Compressing must save more than the four bytes of the length.
    for size in range(14, 19):
        t = Target(config=3)
        yield "barely compressed", net([go, say(9, bytes(size)), state], *[t] * 8, zlib=True)
    for q in (1, 2, 3):
        yield talk("first one while waiting", [f(1, 1, d[0]), f(2, 2, d[2])], 4, before=wait_for(q))


SUITES = {"netdimm.netdimm": (netdimm_cases, 70), "netdimm.message": (message_cases, 60)}
