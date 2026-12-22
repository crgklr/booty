"""The same comparison over real connections: both versions talk to a pretend cabinet on 127.0.0.1 that writes down
every byte. All waits are divided by HURRY, for both versions alike."""
import json
import os
import random
import socket as real_socket
import subprocess
import tempfile
import threading
import time
import types

import original
from cases import OPERATIONS

HURRY = 10
here = threading.local()


class HurriedSocket(real_socket.socket):
    """Real in every way, but on the port of this thread's cabinet and with shorter waits."""

    def settimeout(self, timeout):
        super().settimeout(None if timeout is None else timeout / HURRY)

    def connect(self, address):
        assert address == ("127.0.0.1", 10703)
        super().connect((address[0], here.port))


def cases(rng):
    def case(name, ops, world=None, **more):
        ops = ops if isinstance(ops, list) else [ops]
        return {"id": f"tcp {name}", "ops": ops, "world": world or {}, "ip": "127.0.0.1", "hurry": HURRY, **more}

    game = {"game": 50000}
    for number, op in enumerate(OPERATIONS):
        for name, world in (("empty", {}), ("game", game), ("trickle", {"game": 9000, "trickle": True}), ("off", {"off": True}),
                            ("silent", {"silent": True})):
            yield case(f"op {number} {name}", [op, op], world)
        for reply in range(4):
            for how in ("kind", "short", "long", "cut"):
                yield case(f"op {number} reply {reply} {how}", op, {**game, "spoil": [reply, how]})
    data = rng.randbytes(200_000).hex()
    send = {"op": "send", "data": data}
    after = [{"op": "reboot"}, {"op": "info"}, {"op": "receive"}, {"op": "set_time_limit", "minutes": 10}]
    yield case("send", [send, *after], log="newline")
    yield case("send file", [{**send, "file": True}, *after])
    yield case("send over game", [{"op": "info"}, send, *after], game)
    yield case("send no check", [{**send, "disable_crc_check": True}, *after])
    yield case("send keyed", [{**send, "key": "0123456789abcdef", "disable_now_loading": True}, *after])
    yield case("send canceled", [{**send, "cancel_at": 4}, *after])
    yield case("send nothing", [{**send, "data": ""}, *after])
    for how in ("kind", "short", "cut"):
        yield case(f"send spoiled {how}", [send, *after], {"spoil": [0, how]})
    yield case("slow reader", {"op": "send", "data": rng.randbytes(14_000_000).hex()}, {"slow_start": 400})


def run_original(case, port, outcomes):
    here.port = port
    runner = original.Runner(case)
    steps = runner.run(case["ops"])
    outcomes[case["id"]] = {"steps": steps, "progress": runner.progress, "log": original.plain_numbers(runner.log),
                            "version": runner.dimm.version.value}


def run(rust, seed):
    """Returns the misses and the number of cases."""
    every = list(cases(random.Random(seed)))
    socket = types.SimpleNamespace(socket=HurriedSocket, AF_INET=real_socket.AF_INET, SOCK_STREAM=real_socket.SOCK_STREAM)
    original.driver.socket = socket
    original.driver.time = types.SimpleNamespace(time=lambda: time.monotonic() * HURRY)
    theirs = {}
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "cases")
        with open(path, "w") as file:
            file.writelines(json.dumps(case) + "\n" for case in every * 2)
        server = subprocess.Popen([rust, "serve", path], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        ports = json.loads(server.stdout.readline())

        # A few at a time: a closed connection keeps the original spinning, and too many of those starve the rest.
        waiting = list(zip(every, ports))

        def work():
            while waiting:
                try:
                    case, port = waiting.pop()
                except IndexError:
                    return
                run_original(case, port, theirs)

        workers = [threading.Thread(target=work) for _ in range(12)]
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join()

        with open(path, "w") as file:
            file.writelines(json.dumps({**case, "port": port}) + "\n" for case, port in zip(every, ports[len(every):]))
        lines = subprocess.run([rust, "tcp", path], stdout=subprocess.PIPE, text=True, check=True).stdout.splitlines()
        recordings = [json.loads(line) for line in server.communicate()[0].splitlines()]

    misses = {}
    for number, (case, line) in enumerate(zip(every, lines, strict=True)):
        ours, ident = json.loads(line), case["id"]
        del ours["connections"]
        ours["log"] = original.plain_numbers(ours["log"])
        ours["received"] = recordings[len(every) + number]
        theirs[ident]["received"] = recordings[number]
        for key, value in json.loads(json.dumps(theirs[ident])).items():
            if value != ours[key]:
                misses[ident] = f"tcp {key}: original {json.dumps(value)[:300]} | rust {json.dumps(ours[key])[:300]}"
                break
    return misses, len(every)
