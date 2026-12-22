"""Runs a case against the original code, and writes down everything it does."""
import contextlib
import io
import os
import random
import re
import socket as real_socket
import struct
import sys
import tempfile
import types
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.realpath(os.path.join(HERE, "..", "..", ".cache", "parity"))
sys.path[:0] = [os.path.join(CACHE, "original"), os.path.join(CACHE, "packages"), os.path.join(HERE, "stubs")]

import netdimm  # noqa: E402
import netdimm.message  # noqa: E402
import netdimm.netdimm  # noqa: E402
from arcadeutils import FileBytes  # noqa: E402

from model import FakeSocket, Hang, World  # noqa: E402

driver = sys.modules["netdimm.netdimm"]
message = sys.modules["netdimm.message"]
FILES = {os.path.realpath(driver.__file__): "netdimm.py", os.path.realpath(message.__file__): "message.py"}


def error_of(error):
    kind = type(error)
    name = kind.__name__
    if kind is struct.error:
        name = "struct.error"
    elif kind is zlib.error:
        name = "zlib.error"
    # Python words these itself, and differently between versions.
    plain = kind in (netdimm.NetDimmException, netdimm.MessageException, Exception)
    return {"error": name, "text": str(error) if plain else ""}


class Cancel(Exception):
    pass


class Runner:
    def __init__(self, case):
        self.case = case
        self.progress = []
        self.log = []
        settings = case.get("settings", {})
        self.dimm = driver.NetDimm(
            case.get("ip", "10.0.0.9"),
            version=netdimm.NetDimmVersionEnum(settings["version"]) if "version" in settings else None,
            target=netdimm.NetDimmTargetEnum(settings["target"]) if "target" in settings else None,
            timeout=settings.get("timeout"),
            log={"newline": self.log_newline, "end": self.log_end}.get(case.get("log")),
        )
        message.send_sequence = case.get("send_sequence", 1)
        message.recv_sequence = -1
        for table in ("chunks", "sizes", "msgids", "timestamp"):
            getattr(message, f"pending_received_{table}").clear()

    # The original accepts both ways of saying how a line ends.
    def log_newline(self, text, newline):
        self.log.append([text, newline])

    def log_end(self, text, end):
        self.log.append([text, end == os.linesep])

    def callback(self, op):
        if not op.get("callback", True):
            return None
        calls = []
        self.progress.append(calls)

        def progress(done, total):
            calls.append([done, total])
            if len(calls) == op.get("cancel_at"):
                raise Cancel()

        return progress

    def run(self, ops):
        return [self.step(op) for op in ops]

    def step(self, op):
        try:
            return {"value": self.perform(op)}
        except Cancel:
            return {"error": "canceled", "text": ""}
        except Exception as error:
            return error_of(error)

    def perform(self, op):
        dimm, name = self.dimm, op["op"]
        private = {
            "host_mode": "get_host_mode", "dimm_mode": "get_dimm_mode", "close": "close",
            "set_host_mode": "set_host_mode", "set_dimm_mode": "set_dimm_mode",
        }
        size = netdimm.PeekPokeTypeEnum(op["size"]) if "size" in op else None
        if name == "connection":
            with dimm.connection():
                return self.run(op["ops"])
        if name in private:
            return getattr(dimm, "_NetDimm__" + private[name])(*([op["mode"]] if "mode" in op else []))
        if name == "info":
            info = dimm.info()
            return [info.current_game_crc, info.current_game_size, info.game_crc_status.value, info.memory_size,
                    info.firmware_version.value, info.available_game_memory, info.control_address]
        if name == "send":
            data = bytes.fromhex(op["data"])
            with tempfile.TemporaryFile() as handle:
                if op.get("file"):
                    handle.write(data)
                    data = FileBytes(handle)
                extra = {}
                if "key" in op:
                    extra["key"] = bytes.fromhex(op["key"])
                for option in ("disable_crc_check", "disable_now_loading"):
                    if option in op:
                        extra[option] = op[option]
                return dimm.send(data, progress_callback=self.callback(op), **extra)
        if name == "receive":
            data = dimm.receive(self.callback(op))
            return None if data is None else data.hex()
        if name == "send_chunk":
            return dimm.send_chunk(op["offset"], bytes.fromhex(op["data"]))
        if name == "receive_chunk":
            return dimm.receive_chunk(op["offset"], op["length"]).hex()
        if name == "set_time_limit":
            return dimm.set_time_limit(op["minutes"])
        if name in ("reboot", "wipe_current_game"):
            return getattr(dimm, name)()
        if name == "peek":
            return dimm.peek(op["address"], size)
        if name == "poke":
            return dimm.poke(op["address"], size, op["value"])
        if name == "crc":
            data = bytes.fromhex(op["data"])
            with tempfile.TemporaryFile() as handle:
                handle.write(data)
                assert driver.NetDimm.crc(FileBytes(handle)) == driver.NetDimm.crc(data)
            return driver.NetDimm.crc(data)
        if name == "repr":
            return repr(dimm)
        if name == "checksum":
            return [message.checksum_valid(op["value"], op["seed"]), message.checksum_stamp(op["value"], op["seed"])]
        if name == "register":
            function = getattr(message, op["function"])
            return function(dimm, op["value"]) if "value" in op else function(dimm)
        if name == "send_packet":
            return message.send_packet(dimm, bytes.fromhex(op["data"]))
        if name == "receive_packet":
            data = message.receive_packet(dimm)
            return None if data is None else data.hex()
        if name == "send_message":
            body = bytes.fromhex(op["data"])
            built = message.Message(op["id"], body) if body else message.Message(op["id"])
            return self.printed(lambda: message.send_message(dimm, built, **self.verbose(op)))
        if name == "receive_message":
            got = self.printed(lambda: message.receive_message(dimm, **self.verbose(op)))
            return None if got is None else [got.id, got.data.hex()]
        if name == "constants":
            return {key: value for key, value in vars(message).items()
                    if key.isupper() and isinstance(value, (int, float))}
        if name == "enums":
            kinds = [netdimm.NetDimmVersionEnum, netdimm.NetDimmTargetEnum, netdimm.CRCStatusEnum,
                     netdimm.PeekPokeTypeEnum]
            timeouts = {target.value: seconds for target, seconds in driver.NetDimm.DEFAULT_TIMEOUTS.items()}
            return [[member.value for member in kind] for kind in kinds] + [timeouts]
        if name == "packet":
            data = bytes.fromhex(op["data"])
            built = driver.NetDimmPacket(op["kind"], op["flags"], data) if data else \
                driver.NetDimmPacket(op["kind"], op["flags"])
            return [built.pktid, built.flags, built.data.hex(), built.length]
        raise AssertionError(name)

    @staticmethod
    def verbose(op):
        return {"verbose": True} if op.get("verbose") else {}

    def printed(self, call):
        out = io.StringIO()
        try:
            with contextlib.redirect_stdout(out):
                return call()
        finally:
            self.log += [[line, True] for line in out.getvalue().splitlines()]


def plain_numbers(log):
    """Take the measured times out of the lines and put them behind: [text, newline, times]."""
    timed = re.compile(r"(?<=in )\S+(?= seconds)|(?<=took )\S+(?= seconds)")
    return [line if len(line) == 3 else [timed.sub("#", line[0]), line[1], [float(time) for time in timed.findall(line[0])]]
            for line in log]


def same_log(one, other):
    """Times may differ by a microsecond: the two languages add up small numbers differently."""
    return len(one) == len(other) and all(
        a[:2] == b[:2] and len(a[2]) == len(b[2]) and all(abs(x - y) <= 1e-6 for x, y in zip(a[2], b[2]))
        for a, b in zip(one, other))


def run_case(case):
    """The outcome of one case, and what the Rust version needs to go through the same."""
    world = World(random.Random(case["id"]), case["world"])

    def make_socket(family, kind):
        assert (family, kind) == (real_socket.AF_INET, real_socket.SOCK_STREAM)
        return FakeSocket(world, real_socket.socket(family, kind))

    driver.socket = types.SimpleNamespace(
        socket=make_socket, AF_INET=real_socket.AF_INET, SOCK_STREAM=real_socket.SOCK_STREAM)
    driver.time = message.time = types.SimpleNamespace(time=lambda: world.clock.now)
    saved = dict(os.environ)
    os.environ.update(case.get("env", {}))
    steps, took = [], []
    try:
        runner = Runner(case)
        for op in case["ops"]:
            world.clock.start_step()
            steps.append(runner.step(op))
            took.append(world.clock.now - world.clock.began)
    except Hang:
        steps.append({"error": "hang", "text": ""})
        took.append(float("inf"))
    finally:
        os.environ.clear()
        os.environ.update(saved)
    outcome = {
        "steps": steps,
        "progress": runner.progress,
        "log": plain_numbers(runner.log),
        "version": runner.dimm.version.value,
        "connections": [
            {"connect": c["connect"], "timeouts": c["timeouts"], "sent": c["sent"].hex(), "order": c["order"],
             "closed": c["closed"], "left": 0}
            for c in world.connections if c["connect"]
        ],
    }
    script = [{"result": c["connect"][3], "events": c["events"], "send_limit": c.get("send_limit"),
               "half_sends": case["world"].get("half_sends", False)}
              for c in world.connections if c["connect"]]
    return outcome, script, took
