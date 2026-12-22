#!/usr/bin/env python3
"""The original after a connection that comes late, over real TCP on 127.0.0.1.

A full waiting line makes Linux drop the first knock, so connecting takes over the original's one second. Then the
line is emptied, the system knocks again, and the connection the original kept is open. Shows what it sends next."""
import socket
import sys
import threading
import time

import original  # noqa: F401  (finds the source)
import netdimm.netdimm as nd

server = socket.socket()
server.bind(("127.0.0.1", 0))
server.listen(0)
port = server.getsockname()[1]


class Client(socket.socket):
    def connect(self, address):
        super().connect(("127.0.0.1", port))


class Sockets:
    AF_INET, SOCK_STREAM = socket.AF_INET, socket.SOCK_STREAM
    socket = Client


nd.socket = Sockets
filler = [socket.socket() for _ in range(1)]
for f in filler:
    f.connect(("127.0.0.1", port))
dimm = nd.NetDimm("127.0.0.1", timeout=5)
try:
    dimm.reboot()
    sys.exit("the first call connected; the waiting line was not full")
except nd.NetDimmException as e:
    print("first call: ", e, "/", repr(e.__cause__))
got = []


def serve():
    server.accept()
    conn, _ = server.accept()
    conn.settimeout(5)
    got.append(conn.recv(100))


t = threading.Thread(target=serve, daemon=True)
t.start()
time.sleep(4)
for n in (2, 3):
    try:
        dimm.reboot()
        print(f"call {n}:      worked, on the late connection")
    except nd.NetDimmException as e:
        print(f"call {n}:     ", e, "/", repr(e.__cause__))
t.join(6)
print("arrived:    ", got[0].hex() if got else "nothing")
