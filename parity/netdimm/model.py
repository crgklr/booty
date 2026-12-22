"""A cabinet for the original to talk to, in memory and with its own clock.

Everything the original gets back is written down, so the Rust version can be given exactly the same.
This model comes from the same source as the port. It proves that both behave alike, not that a real NetDIMM agrees.
"""
import struct

SEND_STATUS, RECV_STATUS, DATA, CONFIG = 0xC0DE20, 0xC0DE30, 0xC0DE10, 0xC0DE40
SEEDS = {SEND_STATUS: 3, RECV_STATUS: 7, CONFIG: 19}


def stamp(value, seed):
    total = (value & 0xFF) + ((value >> 8) & 0xFF) + ((value >> 16) & 0xFF) + seed
    return (((~total) & 0xFF) << 24) | (value & 0xFFFFFF)


def packet(kind, flags, data=b""):
    return struct.pack("<I", (kind << 24) | (flags << 16) | len(data)) + data


class Hang(BaseException):
    """The original would never return. Not an Exception, so its own handlers cannot catch this."""


class Clock:
    def __init__(self, most_steps):
        self.now, self.most_steps = 0.0, most_steps
        self.start_step()

    def start_step(self):
        self.began, self.steps = self.now, 0

    def advance(self, seconds):
        self.now += seconds
        self.steps += 1
        # Nothing the original can finish takes this long. If it could, the judge would report a miss.
        took = self.now - self.began
        # Rust gives up after 100 useless packets. That can be over an hour with slow answers, and 200,000 steps when
        # they come one byte at a time. This has to be longer, so such cases allow more steps.
        if took > 50_000 or (took > 300 and self.steps > self.most_steps):
            raise Hang()


class Program:
    """A homebrew program that speaks the packet protocol, with as many faults as asked for."""

    def __init__(self, rng, spec):
        self.rng = rng
        self.spec = spec
        self.outgoing = [bytes.fromhex(p) for p in spec.get("outgoing", [])]
        self.place = spec.get("place", 0)
        self.expected = spec.get("expected", 0)
        self.got = {}
        self.other = {}

    def odd(self, name):
        return self.rng.random() < self.spec.get(name, 0)

    def peek(self, address):
        if address in SEEDS:
            if self.odd("zeros"):
                return 0
            if self.odd("ones"):
                return 0xFFFFFFFF
            if self.odd("noise") or (self.got and self.spec.get("dies")):
                return self.rng.getrandbits(32)
        if address == CONFIG:
            return stamp(self.spec.get("config", 3), 19)
        if address == SEND_STATUS:
            if not self.outgoing:
                return stamp(0, 3)
            if not self.outgoing[0]:
                self.outgoing.pop(0)  # An empty entry is a pause: nothing now, more at the next look.
                return stamp(0, 3)
            return stamp((len(self.outgoing[0]) << 12) | self.place, 3)
        if address == RECV_STATUS:
            if self.odd("confused"):
                return stamp(self.rng.getrandbits(24), 7)
            if self.expected and self.spec.get("indecisive"):
                return stamp((self.expected << 12) | self.rng.choice([1, 2, 4]), 7)
            missing = [i for i in range(0, self.expected, 3) if i not in self.got]
            if self.expected and not missing:
                self.expected, self.got = 0, {}
            return stamp((self.expected << 12) | (missing[0] if missing and self.got else 0), 7)
        if address == DATA:
            data = self.outgoing[0] if self.outgoing else b""
            if self.place >= len(data):
                return self.rng.choice([0, 0xFFFFFFFF])
            place, self.place = self.place, self.place + 3
            if self.odd("lost_reads"):
                return self.rng.choice([0, 0xFFFFFFFF])
            piece = data[place:place + 3].ljust(3, b"\0")
            return ((place // 3 + 1 & 0xFF) << 24) | int.from_bytes(piece, "big")
        return self.other.get(address, 0x12345678)

    def poke(self, address, value):
        if address == SEND_STATUS:
            self.place = value & 0xFFF
            if self.outgoing and self.place == len(self.outgoing[0]):
                if not self.spec.get("forever"):
                    self.outgoing.pop(0)
                self.place = 0
        elif address == RECV_STATUS:
            self.expected, self.got = (value >> 12) & 0xFFF, {}
        elif address == DATA:
            if not self.odd("lost_writes"):
                self.got[((value >> 24) - 1) * 3] = value & 0xFFFFFF
        else:
            self.other[address] = value


class Dimm:
    """Turns requests into replies. `spec` sets what it reports and what goes wrong with which reply."""

    def __init__(self, rng, spec):
        self.rng = rng
        self.spec = spec
        self.memory = bytearray.fromhex(spec.get("memory", ""))
        self.program = Program(rng, spec.get("program", {}))
        self.modes = {0x07: spec.get("host_mode", 0), 0x08: spec.get("dimm_mode", 0)}
        self.replies = 0

    def download(self, address, size):
        spec = self.spec
        if address == 0xFFFEFFE0:
            data = struct.pack("<I", spec.get("status", 2))
        elif address == 0xFFFF0004:
            data = struct.pack("<I", spec.get("size", len(self.memory)))
        else:
            data = bytes(self.memory[address:address + size]).ljust(size, b"\xEE")
        if spec.get("oversize"):
            data += b"extra!"
        limit = spec.get("piece", 8192)
        pieces = [data[i:i + limit] for i in range(0, len(data), limit)]
        for number, piece in enumerate(pieces):
            last = number + 1 == len(pieces) and not spec.get("endless")
            yield 0x04, 0x81 if last else 0x80, struct.pack("<IIH", number + 1, (address + number * limit) & 0xFFFFFFFF, 0) + piece

    def answer(self, kind, data):
        if kind in self.modes:
            value = struct.unpack("<I", data)[0]
            self.modes[kind] = (self.modes[kind] & (value >> 8) & 0xFF) | (value & 0xFF)
            yield kind, 0, struct.pack("<I", self.modes[kind] | self.spec.get("mode_noise", 0) << 8)
        elif kind == 0x18:
            info = self.spec.get("info", [12, 0x0317, 480, 512, 0xCAFEF00D])
            yield 0x18, 0, struct.pack("<HHHHI", *info)
        elif kind == 0x05:
            yield from self.download(*struct.unpack("<II", data))
        elif kind == 0x16:
            yield 0x10, 0, struct.pack("<II", 1, self.spec.get("control", 0x0C080000))
        elif kind == 0x10:
            yield 0x10, 0, struct.pack("<II", 1, self.program.peek(struct.unpack("<II", data)[0]))
        elif kind == 0x11:
            address, _, value = struct.unpack("<III", data)
            self.program.poke(address, value)

    def handle(self, kind, data):
        """The replies to one request, as bytes, with this reply's fault applied."""
        for reply_kind, flags, body in self.answer(kind, data):
            fault = self.spec.get("faults", {}).get(str(self.replies))
            self.replies += 1
            if fault == "kind":
                reply_kind ^= 0x20
            elif fault == "short":
                body = body[:-1]
            elif fault == "long":
                body += b"\0"
            elif fault == "empty":
                body = b""
            elif fault == "header_only":
                body = body[:10]
            elif fault == "flags":
                flags ^= 1
            wire = packet(reply_kind, flags, body)
            if fault == "noise":
                wire = self.rng.randbytes(len(wire))
            if fault == "cut":
                yield wire[:self.rng.randrange(len(wire))], "eof"
            elif fault in ("eof", "reset", "silent"):
                yield b"", fault
            else:
                yield wire, None


class World:
    """All connections of one case."""

    def __init__(self, rng, spec):
        self.rng = rng
        self.spec = spec
        self.clock = Clock(spec.get("most_steps", 100_000))
        self.dimm = Dimm(rng, spec)
        self.connections = []


class FakeSocket:
    def __init__(self, world, real):
        self.world = world
        self.real = real
        self.timeout = None
        self.record = {"connect": None, "timeouts": [], "sent": bytearray(), "order": [], "events": [], "closed": False}
        self.incoming = []
        self.pending = bytearray()
        self.alive = False
        self.at_end = False
        world.connections.append(self.record)
        self.number = len(world.connections) - 1

    def settimeout(self, timeout):
        self.real.settimeout(timeout)  # Python's own limits apply.
        self.timeout = timeout
        if self.record["connect"]:
            self.record["timeouts"].append(timeout)

    def setblocking(self, blocking):
        assert blocking
        self.timeout = None

    def connect(self, address):
        plan = self.world.spec.get("connect", [])
        result = plan[self.number] if self.number < len(plan) else "ok"
        self.record["connect"] = [address[0], address[1], self.timeout, result]
        if result == "refused":
            raise ConnectionRefusedError()
        if result == "timeout":
            self.world.clock.advance(self.timeout if self.timeout is not None else 130)
            raise TimeoutError()
        self.alive = True

    def note(self, what, amount):
        order = self.record["order"]
        if order and order[-1][0] == what:
            order[-1][1] += amount
        else:
            order.append([what, amount])

    def send(self, data):
        if not self.alive:
            raise BrokenPipeError()
        limit = self.world.spec.get("send_limit")
        room = len(data) if limit is None else limit - len(self.record["sent"])
        if room < len(data) or "send_limit" in self.record:
            self.record.setdefault("send_limit", len(self.record["sent"]))
            raise ConnectionResetError()
        if self.world.spec.get("half_sends") and len(data) > 1000:
            data = data[:len(data) // 2]
        self.at_end = False  # What is read from here on answers another request.
        self.record["sent"] += data
        self.note("send", len(data))
        self.pending += data
        while len(self.pending) >= 4:
            header = struct.unpack("<I", self.pending[:4])[0]
            length = header & 0xFFFF
            if len(self.pending) < 4 + length:
                break
            body = bytes(self.pending[4:4 + length])
            del self.pending[:4 + length]
            for wire, end in self.world.dimm.handle(header >> 24, body):
                self.queue(wire, end)
        return len(data)

    def queue(self, wire, end):
        spec, rng = self.world.spec, self.world.rng
        size = spec.get("dribble")
        while wire:
            amount = len(wire) if size is None else rng.randint(1, size)
            low, high = spec.get("delay", (0.001, 0.001))
            self.incoming.append([rng.uniform(low, high), wire[:amount]])
            wire = wire[amount:]
        if end:
            self.incoming.append([0, end])

    def recv(self, amount):
        clock, events = self.world.clock, self.record["events"]
        if not self.alive:
            raise OSError("not connected")
        if not self.incoming:
            self.incoming.append([0, "silent"])
        delay, what = self.incoming[0]
        if what == "silent":
            delay = float("inf")
        if self.timeout is not None and delay > self.timeout:
            if delay != float("inf"):
                self.incoming[0][0] -= self.timeout
            events.append([self.timeout, "timeout"])
            clock.advance(self.timeout)
            raise TimeoutError()
        if delay == float("inf"):
            events.append([0, "silent"])
            raise Hang()
        if what == "eof":
            # The original spins on a closed connection. Rust gives up at once, so give it the same time to pass.
            if not self.at_end:
                events.append([0, "eof"])
            self.at_end = True
            events[-1][0] += 0.25
            clock.advance(0.25)
            return b""
        self.incoming.pop(0)
        if what == "reset":
            events.append([delay, "reset"])
            clock.advance(delay)
            raise ConnectionResetError()
        data, rest = what[:amount], what[amount:]
        if rest:
            self.incoming.insert(0, [0, rest])
        events.append([delay, data.hex()])
        self.note("receive", len(data))
        clock.advance(delay)
        return data

    def close(self):
        self.record["closed"] = True
        self.real.close()
