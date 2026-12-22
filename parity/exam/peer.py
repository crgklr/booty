"""The pretend cabinet, and the clock. The original runs against these instead of a real socket and a
real clock, so timeouts are exact and instant. `tcp.py` replays the same scripts over real TCP."""


class Hang(BaseException):
    """The original would never return."""


class ExamBug(BaseException):
    """The pretend cabinet itself failed. Never part of an answer: it stops the run."""


class Clock:
    def __init__(self):
        self.now = 1_000_000.0
        self.calls = 0

    def time(self):
        self.now += 1e-7
        self.calls += 1
        if self.calls > 400_000:
            raise Hang("clock")
        return self.now


class Link:
    """One connection. `script` is a list of steps, or `model` answers packets and the steps are recorded."""

    def __init__(self, net, plan):
        self.net = net
        self.how = plan.get("connect", "ok")
        self.steps = list(plan.get("steps", []))
        self.model = plan.get("model")
        self.recorded = list(self.steps)
        self.pos = 0
        self.sent = bytearray()
        self.parsed = 0
        self.incoming = bytearray()
        self.ended = None
        self.wait = 0.0

    def feed_model(self):
        while len(self.sent) - self.parsed >= 4:
            size = int.from_bytes(self.sent[self.parsed:self.parsed + 2], "little")
            if len(self.sent) - self.parsed < 4 + size:
                return
            pkt = bytes(self.sent[self.parsed:self.parsed + 4 + size])
            self.parsed += 4 + size
            try:
                steps = self.model(pkt[3], pkt[2], pkt[4:])
            except Exception as e:
                raise ExamBug(pkt[:40].hex()) from e
            if steps:
                new = [["r", self.parsed], *steps]
                self.recorded += new
                self.steps += new


def value_bytes(v):
    from values import blob
    return blob(v)


class FakeSocket:
    def __init__(self, net):
        self.net = net
        self.timeout = None
        self.link = None
        self.closed = False
        net.sockets.append(self)

    def settimeout(self, t):
        if t is not None and t < 0:
            raise ValueError("Timeout value out of range")
        self.timeout = t
        self.net.info.append(["settimeout", t])

    def setblocking(self, flag):
        self.timeout = None if flag else 0.0
        self.net.info.append(["setblocking", flag])

    def connect(self, address):
        self.net.info.append(["connect", address[0], address[1]])
        if self.net.next >= len(self.net.plans):
            raise ConnectionRefusedError(111, "Connection refused")
        link = Link(self.net, self.net.plans[self.net.next])
        self.net.next += 1
        self.net.links.append(link)
        if link.how == "refused":
            raise ConnectionRefusedError(111, "Connection refused")
        if link.how == "timeout":
            self.net.clock.now += self.timeout or 0
            raise TimeoutError("timed out")
        self.link = link

    def send(self, data):
        if self.closed:
            raise OSError(9, "Bad file descriptor")
        link = self.link
        if link is None:
            raise BrokenPipeError(32, "Broken pipe")
        self.net.budget()
        limit = None
        for step in link.steps:
            if step[0] == "sendfail" and len(link.sent) >= step[1]:
                raise BrokenPipeError(32, "Broken pipe")
            if step[0] == "sendmax":
                limit = step[1]
        took = data if limit is None else data[:limit]
        link.sent += took
        if link.model:
            link.feed_model()
        return len(took)

    def recv(self, n):
        if self.closed:
            raise OSError(9, "Bad file descriptor")
        link = self.link
        if link is None:
            raise OSError(107, "Transport endpoint is not connected")
        self.net.budget()
        waited = 0.0
        while not link.incoming:
            if link.ended == "eof":
                self.net.clock.now += 0.25
                return b""
            if link.ended == "rst":
                raise ConnectionResetError(104, "Connection reset by peer")
            step = link.steps[link.pos] if link.pos < len(link.steps) else ["hang"]
            kind = step[0]
            if kind in ("sendfail", "sendmax"):
                link.pos += 1
            elif kind == "r" and len(link.sent) >= step[1]:
                link.pos += 1
            elif kind in ("r", "hang"):
                if self.timeout is None:
                    raise Hang("recv without a timeout")
                self.net.clock.now += self.timeout - waited
                raise TimeoutError("timed out")
            elif kind == "t":
                left = step[1] - link.wait
                if self.timeout is not None and waited + left >= self.timeout:
                    link.wait += self.timeout - waited
                    self.net.clock.now += self.timeout - waited
                    raise TimeoutError("timed out")
                self.net.clock.now += left
                waited += left
                link.wait = 0.0
                link.pos += 1
            elif kind == "s":
                link.incoming += value_bytes(step[1])
                link.pos += 1
            elif kind in ("eof", "rst"):
                link.ended = kind
                link.pos += 1
            else:
                raise ValueError(step)
        got = bytes(link.incoming[:n])
        del link.incoming[:n]
        return got

    def close(self):
        self.closed = True
        self.net.info.append(["close"])


class FakeNet:
    """Stands in for the `socket` module inside netdimm.netdimm."""
    AF_INET = 2
    SOCK_STREAM = 1

    def __init__(self, plans, clock):
        self.plans = plans
        self.clock = clock
        self.next = 0
        self.links = []
        self.sockets = []
        self.info = []
        self.count = 0

    def socket(self, family, kind):
        return FakeSocket(self)

    def budget(self):
        self.count += 1
        if self.count > 60_000:
            raise Hang("network")

    def wire(self):
        return [split_packets(bytes(link.sent)) for link in self.links]

    def recorded(self):
        out = []
        for plan, link in zip(self.plans, self.links):
            entry = {"steps": link.recorded if link.model else plan.get("steps", [])}
            if link.how != "ok":
                entry["connect"] = link.how
            out.append(entry)
        return out + [p for p in self.plans[len(self.links):] if "model" not in p]


def split_packets(raw):
    """Cut a byte stream into NetDIMM packets by their own length field; a cut-off tail stays as it is."""
    from values import out
    packets, at = [], 0
    while at < len(raw):
        size = 4 + int.from_bytes(raw[at:at + 2], "little") if len(raw) - at >= 4 else len(raw) - at
        packets.append(out(raw[at:at + size]))
        at += size
    return packets
