#!/usr/bin/env python3
"""Measures how long the receive buffer of a UDP socket holds the full stream
(16 channels at 48 kHz) while nobody reads it.

Usage: stream_buffer.py [REQUESTED_BYTES ...]     default: 4194304 212992

For each size, the receiver sleeps for a time, then it reads the buffer and
looks for a jump of the sequence. A search finds the longest time with no loss.
The local network interface counts memory differently from a network card, so
the time with a real device can be different.
"""

import socket
import sys
import time

import stream_boards

ts = stream_boards.client()


def lost_after(client, pause):
    """Packets lost, and packets held, for one pause of the receiver."""
    client.subscribe(1, 0xFFFF, lease_ms=60000)
    expected, lost, held = None, 0, 0
    slept = False
    end = None
    client.sock.settimeout(1)
    while end is None or time.monotonic() < end:
        d, _ = client.sock.recvfrom(2048)
        if d[5] != ts.K_DATA:
            continue
        sequence = ts.DATA_HDR.unpack_from(d, 8)[6]
        if expected is not None:
            lost += sequence - expected
        expected = sequence + 1
        if not slept and sequence > 200:
            time.sleep(pause)
            slept = True
            # Read what the buffer holds, with no wait.
            client.sock.settimeout(0)
            try:
                while True:
                    d, _ = client.sock.recvfrom(2048)
                    if d[5] == ts.K_DATA:
                        sequence = ts.DATA_HDR.unpack_from(d, 8)[6]
                        lost += sequence - expected
                        expected = sequence + 1
                        held += 1
            except BlockingIOError:
                pass
            client.sock.settimeout(1)
            end = time.monotonic() + 0.2
    client.unsubscribe()
    return lost, held


with stream_boards.Board("stream_board") as board:
    for size in [int(a) for a in sys.argv[1:]] or [4194304, 212992]:
        client = ts.StreamClient("127.0.0.1", board.port, rcvbuf=size)
        real = client.sock.getsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF)
        low, high = 0.0, 8.0
        while high - low > max(0.002, low * 0.02):
            middle = (low + high) / 2
            lost, held = lost_after(client, middle)
            print(f"  pause {middle * 1000:7.1f} ms: held {held:5d} packets, lost {lost}", flush=True)
            low, high = (middle, high) if lost == 0 else (low, middle)
        print(f"requested {size} bytes, real {real} bytes: no loss up to {low * 1000:.0f} ms", flush=True)
