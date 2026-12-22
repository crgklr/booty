#!/usr/bin/env python3
"""Play the network scripts over real TCP on 127.0.0.1, and check that the original gives the same answers.

    tcp.py runs/1/questions.jsonl runs/1/answers.jsonl [--longest 5]

`play` is the pretend cabinet a port can copy: it follows one connection's steps. Cases marked model_only
need a transport that fails on demand, and cases that wait more than half a second are left out unless --longest says more."""
import argparse
import json
import os
import socket
import struct
import sys
import tempfile
import threading
import time

if os.environ.get("PYTHONHASHSEED") != "0":
    os.execve(sys.executable, [sys.executable, *sys.argv], {**os.environ, "PYTHONHASHSEED": "0", "LC_ALL": "C.UTF-8", "PYTHONUTF8": "1"})

import compare  # noqa: E402
import original  # noqa: E402
from peer import split_packets  # noqa: E402
from values import blob, shrink  # noqa: E402


def play(conn, steps, sent):
    """Follow the steps, then keep reading until the other side closes. `sent` collects what it sent."""
    conn.settimeout(20)
    alive = True

    def read(until):
        nonlocal alive
        while alive and len(sent) < until:
            try:
                got = conn.recv(65536)
            except OSError:
                got = b""
            alive = bool(got)
            sent.extend(got)
    for step in steps:
        if step[0] == "r":
            read(step[1])
        elif step[0] == "t":
            time.sleep(step[1])
        elif step[0] == "s":
            try:
                conn.sendall(blob(step[1]))
            except OSError:
                pass
        elif step[0] == "eof":
            conn.shutdown(socket.SHUT_WR)
        elif step[0] == "rst":
            conn.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            conn.close()
            return
        elif step[0] == "hang":
            break
    read(1 << 60)
    conn.close()


class RealClock:
    now = 1_000_000.0
    time = staticmethod(time.time)


class Server:
    """Stands in for the socket module: port 10703 becomes a port of our own."""
    AF_INET, SOCK_STREAM = socket.AF_INET, socket.SOCK_STREAM

    def __init__(self, plans):
        self.plans, self.logs, self.threads = list(plans), [], []
        self.listener = socket.create_server(("127.0.0.1", 0))
        free = socket.create_server(("127.0.0.1", 0))
        self.nobody = free.getsockname()[1]
        free.close()

    def socket(self, family, kind):
        outer = self

        class Client(socket.socket):
            def connect(self, address):
                assert address == ("127.0.0.1", 10703)
                plan = outer.plans.pop(0) if outer.plans else {"connect": "refused"}
                sent = bytearray()
                if plan.get("connect") == "refused":
                    if "steps" in plan:
                        outer.logs.append(sent)
                    return super().connect(("127.0.0.1", outer.nobody))
                outer.logs.append(sent)
                super().connect(outer.listener.getsockname())
                conn, _ = outer.listener.accept()   # here, not in the thread: connections must keep their order
                t = threading.Thread(target=play, args=(conn, plan.get("steps", []), sent), daemon=True)
                t.start()
                outer.threads.append(t)
        return Client(family, kind)

    def finish(self):
        for t in self.threads:
            t.join(25)
        self.listener.close()
        return [split_packets(bytes(x)) for x in self.logs]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("questions")
    p.add_argument("answers")
    p.add_argument("--longest", type=float, default=0.5, help="leave out cases that wait longer than this many seconds")
    args = p.parse_args()
    answers, done, left, bad, start = compare.load(args.answers), 0, 0, 0, time.time()
    with tempfile.TemporaryDirectory(dir="/dev/shm") as tmp, open(args.questions) as f:
        for q in map(json.loads, f):
            if not q.get("net"):
                continue
            if q.get("model_only") or q["seconds"] > args.longest:
                left += 1
                continue
            case = original.Case(tmp)
            server = Server(q["net"])
            # The runner puts its own pretend network in place; put the real one back at the last moment.
            original_net, original.FakeNet = original.FakeNet, lambda plans, clock, server=server: server
            server.wire, server.info = server.finish, []
            case.clock = RealClock
            try:
                got = case.run(q)
            finally:
                original.FakeNet = original_net
                case.close()
            verdict, why = compare.case(answers[q["id"]], shrink(got))
            done += 1
            if verdict != "match":
                bad += 1
                print(verdict, q["id"], q["kind"], why)
    print(f"{done} cases over TCP, {done - bad} the same, {left} left out, {time.time() - start:.0f} s")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
