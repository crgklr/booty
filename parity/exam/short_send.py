#!/usr/bin/env python3
"""Show, over real TCP on 127.0.0.1, that the original loses data when the cabinet reads slowly.

`sock.send` may take only part of what it is given, and the original ignores how much it took."""
import socket
import threading
import time

import original  # noqa: F401  (finds the source)
from original import nd


def lost(mss, send_buffer, size=8 * 1024 * 1024):
    listener = socket.socket()
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 20000)
    if mss:
        listener.setsockopt(socket.IPPROTO_TCP, socket.TCP_MAXSEG, mss)
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    got = []

    def slow():
        conn, _ = listener.accept()
        total = 0
        while piece := conn.recv(5000):
            total += len(piece)
            time.sleep(0.0002)
        got.append(total)

    class Client(socket.socket):
        def connect(self, address):
            if send_buffer:
                self.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, send_buffer)
            super().connect(listener.getsockname())
    nd.socket = type("Module", (), {"AF_INET": socket.AF_INET, "SOCK_STREAM": socket.SOCK_STREAM, "socket": Client})
    t = threading.Thread(target=slow)
    t.start()
    try:
        nd.NetDimm("127.0.0.1", timeout=15).send_chunk(0, bytes(size))
        how = "no error raised"
    except nd.NetDimmException as e:
        how = str(e)
    t.join()
    want = 4 + size + 14 * (size // 0x8000)
    print(f"segment {mss or 'default'}, send buffer {send_buffer or 'default'}: {how}; {want - got[0]} of {want} bytes lost")


if __name__ == "__main__":
    for mss in (None, 1460):
        for send_buffer in (None, 200000, 40000):
            lost(mss, send_buffer)
