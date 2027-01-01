#!/usr/bin/env python3
"""T9: each end of dshub-tui releases Control, on TCP and UDP.

Usage: tui_end.py DSHUB_TUI

It runs the emulator and dshub-tui in an isolated network (approximately 15 s).
It prints the owner of Control after the end, and the time of the end. For a
silent device, SIGSTOP stops the emulator before the end. It needs no rig.
"""
import signal, socket, struct, sys, time
from pathlib import Path

sys.path.insert(0, str(next(p for p in Path(__file__).resolve().parents if p.name == 'specs') / 'tui/scripts'))
from tui_check import Emulator, Tui, started


def owner():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.settimeout(1)
    s.sendto(struct.pack('<HHi', 6, 2, 0), ('127.0.0.1', 22011))
    return struct.unpack('<hHi', s.recv(8))[2]


def check(udp, end, silent):
    t = Tui('127.0.0.1', *(['--udp'] if udp else []))
    t.wait('Connected')
    t.key('C')
    t.wait('Take Control of')
    t.key('\r')
    t.wait('Control held')
    time.sleep(1.2)                 # the regular reading of the owner agrees
    assert owner() == (2 if udp else 1)
    if silent:
        device.app.send_signal(signal.SIGSTOP)
        time.sleep(.1)
    begin = time.time()
    t.key('q') if end == 'q' else t.app.send_signal(end)
    t.app.wait(5)
    seconds = time.time() - begin
    if silent:
        device.app.send_signal(signal.SIGCONT)
    t.close()
    time.sleep(.2)
    good = seconds < .5 and (silent or owner() == 0)
    name = end if end == 'q' else end.name
    print(f'{"PASS" if good else "FAIL"} {"UDP" if udp else "TCP"} {name}{", silent device" if silent else ""}: '
          f'owner {owner()}, end in {seconds * 1000:.0f} ms', flush=True)
    return good


device = Emulator()
try:
    results = [check(udp, end, silent) for udp in (False, True)
               for end, silent in (('q', False), (signal.SIGTERM, False), (signal.SIGHUP, False), ('q', True))]
finally:
    for app in [*started, device.app]:
        if app.poll() is None:
            app.kill()
            app.wait()
sys.exit(0 if all(results) else 1)
