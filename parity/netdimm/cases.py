"""The cases. Written-out ones reach every branch; random ones, from a seed, look for what nobody thought of."""
import random
import struct
import zlib

OPERATIONS = [
    {"op": "info"},
    {"op": "receive"},
    {"op": "reboot"},
    {"op": "wipe_current_game"},
    {"op": "set_time_limit", "minutes": 10},
    {"op": "peek", "address": 0x0C021000, "size": 3},
    {"op": "poke", "address": 0x0C021000, "size": 3, "value": 0xDEADBEEF},
    {"op": "receive_chunk", "offset": 16, "length": 40000},
    {"op": "connection", "ops": [
        {"op": "host_mode"}, {"op": "set_host_mode", "mode": 0x1FF & 0xFF}, {"op": "host_mode"}, {"op": "dimm_mode"},
        {"op": "set_dimm_mode", "mode": 7}, {"op": "dimm_mode"}, {"op": "close"}]},
]


def message_packets(ident, sequence, data, compress=False):
    """How a program cuts up a message."""
    if compress:
        ident, data = ident | 0x8000, struct.pack("<I", len(data)) + zlib.compress(data)
    pieces = [data[i:i + 751] for i in range(0, len(data), 751)] or [b""]
    return [(struct.pack("<HHHH", ident, sequence, len(data) & 0xFFFF, (i * 751) & 0xFFFF) + piece).hex()
            for i, piece in enumerate(pieces)]


def written(rng):
    data = rng.randbytes
    memory = data(70001).hex()

    def case(name, ops, world=None, **more):
        return {"id": name, "ops": ops if isinstance(ops, list) else [ops], "world": world or {}, **more}

    yield case("constants", [{"op": "constants"}, {"op": "enums"}])
    for size in (0, 5):
        yield case(f"packet {size}", {"op": "packet", "kind": 4, "flags": 0x81, "data": data(size).hex()})
    for value, seed in [(0, 0), (0xFC000000, 3), (0xFFFFFFFF, 3), (0xEC000000, 19), (0x123456, 7)]:
        yield case(f"checksum {value:x} {seed}", {"op": "checksum", "value": value, "seed": seed})
    for length in (0, 1, 0x7FFF, 0x8000, 0x8001, 70000):
        yield case(f"crc {length}", {"op": "crc", "data": data(length).hex()})

    # Settings, and what the environment changes.
    for target in ("unknown", "chihiro", "naomi", "triforce"):
        yield case(f"target {target}", [{"op": "repr"}, {"op": "reboot"}], settings={"target": target})
        yield case(f"silent {target}", {"op": "info"}, {"faults": {"0": "silent"}}, settings={"target": target})
    for version in ("UNKNOWN", "1.02", "2.03", "2.06", "2.13", "2.17", "3.01", "3.03", "3.12", "3.17", "4.01", "4.02"):
        number = [0, 0x9999] if version == "UNKNOWN" else [int(version.replace(".", ""), 16)]
        for wire in number:
            yield case(f"version {version} {wire}", [{"op": "repr"}, {"op": "info"}, {"op": "repr"}],
                       {"info": [12, wire, 480, 512, 1]}, settings={"version": version})
    for timeout in (0, 1, 5, 60, 2147483, 2147484, 9223372036, 9223372037, -1):
        yield case(f"timeout {timeout}", [{"op": "repr"}, {"op": "info"}, {"op": "info"}],
                   settings={"timeout": timeout})
    values = ("", "7", " 8 ", "+9", "-3", "1_0", "1__0", "_1", "1_", "x", "0", "1.5", "- 5", "99999999999999999999", "--4")
    for value in values:
        yield case(f"env timeout {value!r}", [{"op": "repr"}, {"op": "info"}, {"op": "reboot"}],
                   env={"NETDIMM_TIMEOUT_SECONDS": value})
    yield case("env timeout loses to argument", {"op": "repr"}, settings={"timeout": 3}, env={"NETDIMM_TIMEOUT_SECONDS": "7"})
    for alternate, normal in (("1", ""), ("1", "1"), ("", "1"), ("", "")):
        env = {"ALTERNATE_TIMEOUT_HANDLING": alternate, "DEFAULT_TIMEOUT_HANDLING": normal}
        for timeout in (5, -1):
            yield case(f"env handling {alternate}/{normal} {timeout}", [{"op": "info"}, {"op": "reboot"}],
                       settings={"timeout": timeout}, env=env)
        yield case(f"env handling {alternate}/{normal} refused", {"op": "info"}, {"connect": ["refused"]}, env=env)
        yield case(f"env handling {alternate}/{normal} timeout", {"op": "info"}, {"connect": ["timeout"]}, env=env)

    # Every operation, when all is well and with every fault at every reply.
    for number, op in enumerate(OPERATIONS):
        world = {"memory": memory}
        yield case(f"op {number}", op, world)
        yield case(f"op {number} twice", [op, op, {"op": "repr"}], world)
        yield case(f"op {number} trickle", op, {"memory": memory[:4000], "dribble": 3})
        yield case(f"op {number} slow", op, {"memory": memory[:400], "dribble": 1, "delay": [2, 4]})
        for result in ("refused", "timeout"):
            yield case(f"op {number} {result}", [op, op, {"op": "repr"}], {**world, "connect": [result]})
        for limit in (0, 3, 4, 8, 20):
            yield case(f"op {number} send limit {limit}", [op, op], {**world, "send_limit": limit})
        for reply in range(7):
            for fault in ("kind", "short", "long", "empty", "header_only", "flags", "noise", "cut", "eof", "reset",
                          "silent"):
                yield case(f"op {number} reply {reply} {fault}", op, {"memory": memory[:40000], "faults": {str(reply): fault}})

    # What the NetDIMM can say about itself.
    for status in (0, 1, 2, 3, 4, 5, 6, 0xFFFFFFFF):
        for size, crc in ((0, 0), (0, 9), (2000, 0), (2000, 9)):
            world = {"status": status, "size": size, "memory": memory[:4000], "info": [12, 0x0317, 480, 512, crc]}
            yield case(f"status {status} {size} {crc}", [{"op": "info"}, {"op": "receive"}], world)
    yield case("oversize register", {"op": "info"}, {"oversize": True})
    yield case("oversize memory", [{"op": "receive"}, {"op": "receive_chunk", "offset": 0, "length": 9}],
               {"memory": memory[:4000], "faults": {}, "piece": 100, "oversize": False})
    yield case("oversize chunk", {"op": "receive_chunk", "offset": 0, "length": 40000}, {"memory": memory, "oversize": True})
    yield case("endless", {"op": "receive_chunk", "offset": 0, "length": 40000}, {"memory": memory, "endless": True})
    yield case("no callback", {"op": "receive", "callback": False}, {"memory": memory})
    for log in ("newline", "end"):
        yield case(f"receive log {log}", {"op": "receive"}, {"memory": memory}, log=log)
        yield case(f"send log {log}", {"op": "send", "data": memory}, log=log)

    # Sending.
    for length in (0, 1, 8, 0x7FFF, 0x8000, 0x8001, 0x10000, 100000):
        for file in (False, True):
            yield case(f"send {length} {file}", [{"op": "send", "data": data(length).hex(), "file": file}, {"op": "reboot"}])
    body = data(0x8000 * 2 + 64).hex()
    for number, extra in enumerate((
            {"key": "0123456789abcdef"}, {"key": "00" * 8}, {"key": ""}, {"key": "ff" * 7}, {"key": "11" * 9},
            {"key": "0101010101010101"}, {"disable_crc_check": True}, {"disable_now_loading": True},
            {"disable_crc_check": True, "disable_now_loading": True, "key": "a1b2c3d4e5f60718"}, {"callback": False})):
        yield case(f"send option {number}", {"op": "send", "data": body, **extra})
    for length in (7, 0x8000 + 4):
        yield case(f"send unaligned {length}", {"op": "send", "data": data(length).hex(), "key": "0123456789abcdef"})
    yield case("send in halves", {"op": "send", "data": body}, {"half_sends": True, "faults": {}})
    for stop in range(1, 7):
        yield case(f"send cancel {stop}", [{"op": "send", "data": body, "cancel_at": stop}, {"op": "info"}])
    for limit in (0, 4, 12, 24, 54, 100, 32900, 32950, 66000, 98500):
        yield case(f"send breaks {limit}", [{"op": "send", "data": body}, {"op": "info"}], {"send_limit": limit})
    for fault in ("kind", "short", "long", "empty", "cut", "eof", "reset", "silent"):
        yield case(f"send host mode {fault}", {"op": "send", "data": body}, {"faults": {"0": fault}})
    for offset, length in ((0, 0), (0, 10), (100, 0x8000), (100, 0x8001), (0xFFFFFF00, 0x8001), (0xFFFF8000, 0x8001)):
        yield case(f"send chunk {offset} {length}", {"op": "send_chunk", "offset": offset, "data": data(length).hex()})
    for offset, length in ((0, 0), (0, 1), (5, 0x8000), (5, 0x8001), (0xFFFFFF00, 0x8001), (0xFFFF8000, 0x9000)):
        yield case(f"receive chunk {offset} {length}", {"op": "receive_chunk", "offset": offset, "length": length},
                   {"memory": memory})
    for size in (1, 2, 3):
        for address in (0x100, 0x101, 0x102, 0x103):
            yield case(f"peek poke {size} {address}", [
                {"op": "peek", "address": address, "size": size},
                {"op": "poke", "address": address, "size": size, "value": 5},
                {"op": "peek", "address": address, "size": size}])
    for minutes in (0, 9, 0xFFFFFFFF):
        yield case(f"time limit {minutes}", {"op": "set_time_limit", "minutes": minutes})
    yield case("raw calls need a connection",
               [{"op": "host_mode"}, {"op": "dimm_mode"}, {"op": "set_host_mode", "mode": 1},
                {"op": "set_dimm_mode", "mode": 1}, {"op": "close"}])
    yield case("one connection for all", {"op": "connection", "ops": OPERATIONS[:8]}, {"memory": memory[:9000]})
    yield case("connection survives an error", {"op": "connection", "ops": [
        {"op": "peek", "address": 1, "size": 3}, {"op": "info"}, {"op": "reboot"}]}, {"faults": {"0": "kind"}})

    # Registers.
    names = ["scratch1", "scratch2", "send_status", "recv_status", "config"]
    for name in names:
        read = {"op": "register", "function": f"read_{name}_register"}
        for fault in ("zeros", "ones", "noise"):
            for chance in (0.5, 0.95):
                yield case(f"read {name} {fault} {chance}", [read, read],
                           {"program": {fault: chance}, "delay": [0.05, 0.3]})
        yield case(f"read {name} ones", [read, read], {"program": {"ones": 1}, "delay": [0.1, 0.4]})
        yield case(f"read {name} noise", [read, read], {"program": {"noise": 1}, "delay": [0.1, 0.4]})
        yield case(f"read {name} breaks", [read, read], {"faults": {"0": "cut"}})
        if name != "config":
            write = {"op": "register", "function": f"write_{name}_register", "value": 0x81234567}
            yield case(f"write {name}", [write, read, {**write, "value": 0}, read])

    # Packets.
    for length in (0, 1, 2, 3, 4, 100, 758, 759, 760):
        for number, program in enumerate(({}, {"expected": 9}, {"expected": length}, {"lost_writes": 0.2},
                                          {"confused": 0.4}, {"zeros": 0.3, "ones": 0.2, "noise": 0.2})):
            yield case(f"send packet {length} {number}", {"op": "send_packet", "data": data(length).hex()},
                       {"program": program, "delay": [0.001, 0.02]})
    yield case("send packet to nobody", {"op": "send_packet", "data": "010203"},
               {"program": {"ones": 1}, "delay": [0.1, 0.2]})
    yield case("send packet slow", {"op": "send_packet", "data": "010203"}, {"program": {"expected": 9}, "delay": [0.7, 0.9]})
    yield case("send packet then nobody", {"op": "send_packet", "data": data(759).hex()},
               {"program": {"dies": True}, "delay": [0.001, 0.3]})
    for length in (0, 1, 3, 4, 100, 757, 759, 762):
        for number, program in enumerate(({}, {"place": 3}, {"lost_reads": 0.2}, {"lost_reads": 0.8},
                                          {"zeros": 0.3, "ones": 0.2, "noise": 0.2})):
            program = {"outgoing": [data(length).hex()] if length else [], **program}
            yield case(f"receive packet {length} {number}", [{"op": "receive_packet"}, {"op": "receive_packet"}],
                       {"program": program, "delay": [0.001, 0.01]})
    for length in (765, 4095):  # More than the protocol can number, so this never ends.
        yield case(f"receive packet {length}", {"op": "receive_packet"},
                   {"program": {"outgoing": [data(length).hex()]}, "delay": [0.4, 0.5]})
    yield case("receive packet from noise", {"op": "receive_packet"}, {"program": {"noise": 1}, "delay": [0.1, 0.2]})
    yield case("receive packet from nobody", {"op": "receive_packet"}, {"program": {"ones": 1}, "delay": [0.1, 0.2]})

    # Messages.
    get = {"op": "receive_message", "verbose": True}
    long, text = data(2000), b"All your base are belong to us. " * 60
    for config in (0, 1, 2, 3):
        for body in (b"", b"short", text, long, bytes(65535)):
            send = {"op": "send_message", "id": 0xC123, "data": body.hex(), "verbose": True}
            for start in (1, 0, 0xFFFF):
                yield case(f"send message {config} {len(body)} {start}", [send, {**send, "verbose": False}, send],
                           {"program": {"config": config}}, send_sequence=start)
            packets = message_packets(0x7FFE, 1, body[:60000], compress=config & 2 != 0 and bool(body))
            yield case(f"receive message {config} {len(body)}", [get, get], {"program": {"config": config, "outgoing": packets}})
    for body in ("", text.hex()):
        yield case(f"send message fails {len(body)}",
                   [{"op": "send_message", "id": 1, "data": body, "verbose": v} for v in (True, False, True)],
                   {"program": {"expected": 9, "confused": 0.9}, "delay": [0.3, 0.5]})
    for op in ({"op": "send_message", "id": 1, "data": "", "verbose": True}, get):
        yield case(f"no config {op['op']}", [op, op], {"program": {"ones": 1}, "delay": [0.1, 0.4]})
    a, b, c = (message_packets(0x11 * n, n, data(1600)) for n in (1, 2, 3))
    last, first = message_packets(5, 0xFFFF, b"last"), message_packets(6, 1, b"first")
    bad = struct.pack("<HHHH", 0x8001, 1, 3, 0).hex()
    broken = struct.pack("<I", 500) + zlib.compress(text)
    whole = zlib.compress(text)

    def raw(ident, body):
        return [(struct.pack("<HHHH", ident, 1, len(body), 0) + body).hex()]

    streams = {
        "three": a + b + c, "cut off first": a[1:] + b, "cut off alone": a[1:], "cut off, gap": a[1:] + c,
        "out of order": a[::-1] + c + b[::-1], "repeats": a + a[:2] + b + b, "wrap": last + first,
        "wrap cut off": message_packets(5, 0xFFFF, data(1600))[1:] + first, "restart": a + b + c + a + b,
        "wrap over time": last + [""] + first + [""] + b, "restart over time": a + b + [""] + c + ["", ""] + a + b,
        "halves over time": a[:1] + [""] + a[1:] + b[:2] + ["", ""] + b[2:],
        "zero after last": last + message_packets(6, 0, b"zero") + first, "dud": ["0011223344"], "empty": first[:1] + ["00" * 8],
        "short compressed": [bad + "010203"], "wrong length": raw(0x8001, broken),
        "bad stream": raw(0x8001, struct.pack("<I", 9) + b"not zlib at all"),
        "short stream": raw(0x8001, struct.pack("<I", len(text)) + whole[:-9]),
        "no checksum": raw(0x8001, struct.pack("<I", len(text)) + whole[:-2]),
        "tail after stream": raw(0x8001, struct.pack("<I", len(text)) + whole + b"tail"),
        "compressed nothing": raw(0x8001, struct.pack("<I", 0) + zlib.compress(b"")),
        "stream missing": raw(0x8001, struct.pack("<I", 0)),
        "odd places": [struct.pack("<HHHH", 1, 1, 10, 5).hex() + "aabb"] + a,
        "long pieces": [struct.pack("<HHHH", 1, 1, 10, 0).hex() + "aa" * 700] + b,
    }
    for name, packets in streams.items():
        for config in (1, 3):
            for delay in (0.001, 0.3):
                yield case(f"stream {name} {config} {delay}", [get] * 6,
                           {"program": {"config": config, "outgoing": packets}, "delay": [delay, delay]})
    # A message that stops halfway and is given up on after three seconds.
    yield case("given up", [get, *[{"op": "info"}] * 12, get, get, get],
               {"program": {"config": 1, "outgoing": first + b[:1] + c}, "delay": [0.2, 0.3]})
    yield case("given up, then resumed", [get, get, *[{"op": "info"}] * 12, get, get, get],
               {"program": {"config": 1, "outgoing": first + b[1:] + c}, "delay": [0.2, 0.3]})


def hopeless():
    """Where the original never returns, or takes in data without end. Rust must stop with an error instead,
    having done exactly the same up to there."""
    slow = [0.4, 0.5]

    def case(name, op, world):
        return {"id": name, "ops": [op], "world": world}

    for name in ("send_status", "recv_status", "config"):
        yield case(f"hang {name}", {"op": "register", "function": f"read_{name}_register"},
                   {"program": {"zeros": 1}, "delay": slow})
    yield case("hang receive packet", {"op": "receive_packet"},
               {"program": {"outgoing": ["010203"], "lost_reads": 1}, "delay": slow})
    yield case("hang send packet", {"op": "send_packet", "data": "0102030405"},
               {"program": {"lost_writes": 1}, "delay": [0.1, 0.15]})
    yield case("hang send packet back and forth", {"op": "send_packet", "data": "0102030405"},
               {"program": {"indecisive": True}, "delay": [0.1, 0.15]})
    yield case("hang receive message", {"op": "receive_message"},
               {"program": {"config": 1, "outgoing": [struct.pack("<HHHH", 1, 1, 900, 0).hex() + "00" * 9], "forever": True},
                "delay": [0.01, 0.012]})


def random_case(seed):
    rng = random.Random(f"case {seed}")
    chance = lambda: rng.choice([0, 0, 0, rng.random() * 0.6])  # noqa: E731
    packets = []
    for sequence in range(rng.randrange(5)):
        body = rng.choice([rng.randbytes(rng.randrange(2300)), b"abc" * rng.randrange(900)])
        number = rng.choice([sequence + 1, sequence + 1, 0xFFFF, 0, rng.randrange(4)])
        packets += message_packets(rng.getrandbits(15), number, body, rng.random() < 0.4)
    for _ in range(rng.choice([0, 0, 0, 2])):
        if packets:
            spot, change = rng.randrange(len(packets)), rng.choice(["lose", "repeat", "replace"])
            if change == "lose":
                packets.pop(spot)
            elif change == "repeat":
                packets.insert(spot, rng.choice(packets))
            else:
                packets[spot] = rng.randbytes(rng.randrange(1, 30)).hex()
    if rng.random() < 0.2:
        rng.shuffle(packets)
    for _ in range(rng.choice([0, 0, 1, 3])):
        packets.insert(rng.randint(0, len(packets)), "")
    memory = rng.randbytes(rng.choice([0, 100, 9000, 40000]))
    world = {
        "memory": memory.hex(),
        "info": [rng.getrandbits(16), rng.choice([0x0317, 0x0401, 0x0402, 0x0213, rng.getrandbits(16)]),
                 rng.getrandbits(16), rng.getrandbits(16), rng.choice([0, rng.getrandbits(32)])],
        "status": rng.choice([0, 1, 2, 2, 2, 3, 4, 5, 5, rng.getrandbits(32)]),
        "size": rng.choice([0, len(memory), len(memory), rng.randrange(50000)]),
        "control": rng.getrandbits(32), "piece": rng.choice([1000, 8192, 32768]),
        "host_mode": rng.getrandbits(8), "dimm_mode": rng.getrandbits(8), "mode_noise": rng.getrandbits(24),
        "delay": rng.choice([[0.002, 0.004], [0.001, 0.05], [0.05, 0.6]]),
        "program": {"config": rng.choice([1, 3, 3, 3, 0, 2]), "outgoing": packets, "place": rng.choice([0, 0, 3]),
                    "expected": rng.choice([0, 0, 7]), "zeros": chance(), "ones": chance(), "noise": chance(),
                    "lost_reads": chance(), "lost_writes": chance(), "confused": chance() / 4},
    }
    if rng.random() < 0.3:
        world["dribble"] = rng.choice([1, 7, 2000])
        if world["dribble"] < 10:
            world["most_steps"] = 500_000
        world["memory"], world["size"] = memory[:900].hex(), min(world["size"], 900)
        if world["delay"][1] > 0.1:
            world["delay"] = [0.001, 0.05]
    if rng.random() < 0.5:
        kinds = ["kind", "short", "long", "empty", "header_only", "flags", "noise", "cut", "eof", "reset", "silent"]
        world["faults"] = {str(rng.randrange(20)): rng.choice(kinds) for _ in range(rng.randrange(1, 3))}
    if rng.random() < 0.1:
        world["send_limit"] = rng.randrange(60000)
    if rng.random() < 0.15:
        world["connect"] = [rng.choice(["ok", "refused", "timeout"]) for _ in range(3)]

    def operation(depth=0):
        kind = rng.choice(["listed", "listed", "send", "chunk", "peek", "poke", "packet", "message", "register", "nest"])
        if kind == "listed":
            return rng.choice(OPERATIONS)
        if kind == "nest":
            if depth:
                return {"op": "info"}
            return {"op": "connection", "ops": [operation(1) for _ in range(rng.randrange(4))]}
        body = rng.randbytes(rng.choice([rng.randrange(20), rng.randrange(100) * 8, rng.randrange(70000)]))
        if kind == "send":
            op = {"op": "send", "data": body.hex(), "file": rng.random() < 0.5,
                  "disable_crc_check": rng.random() < 0.5, "disable_now_loading": rng.random() < 0.5}
            if rng.random() < 0.3:
                op["key"] = rng.randbytes(rng.choice([8, 8, 8, 8, 5])).hex()
            if rng.random() < 0.2:
                op["cancel_at"] = rng.randrange(1, 5)
            return op
        if kind == "chunk":
            offset = rng.choice([rng.randrange(100000), 0xFFFFFFFF - rng.randrange(70000)])
            return rng.choice([{"op": "send_chunk", "offset": offset, "data": body.hex()},
                               {"op": "receive_chunk", "offset": offset, "length": rng.randrange(70000)}])
        if kind in ("peek", "poke"):
            op = {"op": kind, "address": rng.getrandbits(32), "size": rng.randint(1, 3)}
            return op if kind == "peek" else {**op, "value": rng.getrandbits(32)}
        if kind == "packet":
            return rng.choice([{"op": "receive_packet"}, {"op": "send_packet", "data": body[:rng.randrange(765)].hex()}])
        if kind == "message":
            return rng.choice([{"op": "receive_message", "verbose": rng.random() < 0.5}] * 2 + [
                {"op": "send_message", "id": rng.getrandbits(16), "data": body[:3000].hex(), "verbose": rng.random() < 0.5}])
        name = rng.choice(["scratch1", "scratch2", "send_status", "recv_status"])
        return rng.choice([{"op": "register", "function": f"read_{name}_register"},
                           {"op": "register", "function": f"write_{name}_register", "value": rng.getrandbits(32)}])

    settings = {}
    if rng.random() < 0.5:
        settings["target"] = rng.choice(["naomi", "chihiro", "triforce", "unknown"])
    if rng.random() < 0.3:
        settings["timeout"] = rng.choice([1, 5, 30])
    return {"id": f"random {seed}", "ops": [operation() for _ in range(rng.randint(1, 6))], "world": world,
            "settings": settings, "log": rng.choice([None, "newline", "end"]),
            "send_sequence": rng.choice([1, 1, 0, 0xFFFE])}
