#!/usr/bin/env python3
"""Moves the emulated CNC on this computer, so that its values change.

It takes Control over UDP on 127.0.0.1, so a TCP client can only monitor. Use
it only in a network namespace: never with a physical device.
"""
import socket, struct, time

link = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
link.settimeout(1)


def send(kind, address, value):
    link.sendto(struct.pack('<HHi', kind, address, value), ('127.0.0.1', 22011))
    status = struct.unpack('<h', link.recv(64)[:2])[0]
    assert status >= 0, f'the emulator refused {kind} {address} {value}: {status}'


def start():
    send(5, 0, 2)  # Control for UDP
    send(0, 0, 0)  # all motors on
    send(0, 8, 0)  # spindle on


if __name__ == '__main__':
    start()
    n = 0
    while True:
        side = 1 if n % 2 == 0 else -1
        for address, value in ((10, 40000 * side), (11, -30000 * side), (12, 9000 + 5000 * side), (13, 6000 + 3000 * side)):
            send(2, address, value)
        n += 1
        time.sleep(4)
