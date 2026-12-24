#!/usr/bin/env python3
"""Records byte vectors of the stream protocol as JSON.

Usage: record_stream_vectors.py OUTPUT.json

Each vector has the bytes as sent (hex) and the fields that the reference
client test_stream.py reads from them. The devices are sim_board and
stream_board. DSHub code takes no part, so the vectors are an independent
check of the DSHub protocol code.
"""

import json
import sys
import time

import stream_boards

ts = stream_boards.client()


class Tap:
    """A socket that keeps the bytes of each datagram."""

    def __init__(self, inner):
        self.inner, self.sent, self.got = inner, [], []

    def sendto(self, data, to):
        self.sent.append(data)
        return self.inner.sendto(data, to)

    def recvfrom(self, size):
        data, source = self.inner.recvfrom(size)
        self.got.append(data)
        return data, source

    def __getattr__(self, name):
        return getattr(self.inner, name)


def open_client(board):
    client = ts.StreamClient("127.0.0.1", board.port)
    client.sock = Tap(client.sock)
    return client


vectors = []


def control(name, client, call):
    """Records the request and the reply of one call of the reference client."""
    client.sock.sent.clear()
    client.sock.got.clear()
    fields = call()
    kind = client.sock.sent[-1][5] | ts.REPLY
    reply = [d for d in client.sock.got if d[5] == kind][-1]
    vectors.append({"name": name, "request": client.sock.sent[-1].hex(), "reply": reply.hex(), "fields": fields})
    return fields


def data(name, client, types, want=lambda h: True, first_wins=False, seconds=2.0):
    """Records the next data packet for which `want` is true."""
    end = time.monotonic() + seconds
    client.sock.settimeout(seconds)
    while time.monotonic() < end:
        d, _ = client.sock.recvfrom(2048)
        if d[5] != ts.K_DATA:
            continue
        flags = ts.HDR.unpack_from(d)[3]
        src, version, _, mask, dec, count, sequence, first, gap = ts.DATA_HDR.unpack_from(d, 8)
        h = {"flags": flags, "source": src, "descriptor_version": version, "mask": mask, "decimation": dec & 0x7FFF,
             "mode": dec >> 15, "frame_count": count, "sequence": sequence, "first_index": first, "gap_frames": gap}
        if want(h):
            frames = ts.decode_frames(d[36:], count, types)
            h.update(types=types, first_frame=list(frames[0]), last_frame=list(frames[-1]))
            vectors.append({"name": name, "data": d.hex(), "fields": h})
            return h
    raise SystemExit(f"{name}: no such packet")


def raw(client, kind, version=ts.VERSION, body=b""):
    """A request that the reference client cannot make. Returns the status."""
    client.sock.sendto(ts.HDR.pack(ts.MAGIC, version, kind, 0) + body, client.addr)
    client.sock.settimeout(1)
    while True:
        d, _ = client.sock.recvfrom(2048)
        if d[5] == kind | ts.REPLY:
            return {"status": ts.STATUS_NAMES[d[8]]}


with stream_boards.Board("sim_board") as board:
    a, b = open_client(board), open_client(board)
    control("sim describe list", a, a.describe)
    control("sim describe source", a, lambda: a.describe(1))
    control("sim describe bad source", a, lambda: a.describe(9))
    control("sim subscribe", a, lambda: a.subscribe(1, 0xFF))
    data("sim data", a, ["I32"] * 8)
    control("sim status", b, b.status)
    control("sim subscribe full", b, lambda: b.subscribe(1, 1))
    control("sim renew not subscribed", b, lambda: raw(b, ts.K_RENEW))
    control("sim renew", a, lambda: raw(a, ts.K_RENEW))
    control("sim subscribe bad source", a, lambda: a.subscribe(9, 1))
    control("sim subscribe bad mask", a, lambda: a.subscribe(1, 0x100))
    control("sim subscribe bad decimation", a, lambda: a.subscribe(1, 1, 0))
    control("sim bad version", a, lambda: raw(a, ts.K_STATUS, version=2))
    control("sim bad request", a, lambda: raw(a, 9))
    control("sim subscribe mask pick", a, lambda: a.subscribe(1, 0x05, 10, 0, 1500))
    data("sim data mask pick", a, ["I32"] * 2, lambda h: h["mask"] == 5)
    control("sim subscribe mean", a, lambda: a.subscribe(1, 0xFF, 48, 1))
    data("sim data mean", a, ["F32"] * 8, lambda h: h["mode"] == 1)
    control("sim unsubscribe", a, lambda: {"status": a.unsubscribe()})

KINDS = ["I32"] * 8 + ["F32"] * 7 + ["U32"]
with stream_boards.Board("stream_board") as board:
    a = open_client(board)
    control("board describe source", a, lambda: a.describe(1))
    control("board subscribe", a, lambda: a.subscribe(1, 0xFFFF))
    data("board data", a, KINDS)
    board.say("gap 1000")
    data("board data gap", a, KINDS, lambda h: h["gap_frames"] > 0)
    board.say("scale 2e-5")
    data("board data descriptor change", a, KINDS, lambda h: h["flags"] & ts.FLAG_DESCRIPTOR)
    control("board describe changed source", a, lambda: a.describe(1))
    board.say("drop 3", 0.1)
    control("board status after 3 drops", a, a.status)
    control("board subscribe again", a, lambda: a.subscribe(1, 0xFFFF, 1, 0, 5000))
    # The last, partial packet goes out up to 10 ms after the freeze.
    board.say("freeze", 0)
    data("board data frozen", a, KINDS, lambda h: h["flags"] & ts.FLAG_FROZEN)
    control("board status frozen", a, a.status)
    board.say("run")
    control("board subscribe mean", a, lambda: a.subscribe(1, 0xFFFF, 48, 1))
    data("board data mean", a, ["F32"] * 15 + ["U32"], lambda h: h["mode"] == 1)
    a.unsubscribe()

with open(sys.argv[1], "w") as out:
    out.write("[\n" + ",\n".join("  " + json.dumps(v) for v in vectors) + "\n]\n")
print(f"{len(vectors)} vectors")
