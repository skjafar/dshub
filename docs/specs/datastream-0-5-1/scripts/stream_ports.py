#!/usr/bin/env python3
"""T4: the stream starts with an empty address, on the default port and on an edited one.

Usage: stream_ports.py DSHUB_TUI STREAM_DEVICE

It runs the emulator, the test device of the stream and dshub-tui in an isolated
network (approximately 10 s). It needs no rig.
"""
import os, subprocess, sys, time
from pathlib import Path

sys.path.insert(0, str(next(p for p in Path(__file__).resolve().parents if p.name == 'specs') / 'tui/scripts'))
from tui_check import Emulator, Tui, started

device = Emulator()
ports = {22012: 'default', 23012: 'edited'}
try:
    for port, name in ports.items():
        # Only this port has a stream.
        source = subprocess.Popen([os.path.abspath(sys.argv[2]), str(port)], stdin=subprocess.PIPE,
                                  stdout=subprocess.DEVNULL)
        started.append(source)
        time.sleep(.4)
        t = Tui()
        t.wait('Not connected')
        t.wait('Space TCP/UDP')
        if name == 'edited':
            # The address box has the keys at the start.
            t.key('\x1b')
            t.wait('O Ports')
            t.key('o')
            t.wait('Default ports')
            t.key('\x1b[B', '\x1b[B', '\x15', str(port), '\r')
            t.key('i')
        t.key(*'127.0.0.1', '\r')
        t.wait('127.0.0.1:22009')
        t.key('7')
        t.wait('S starts a stream')
        t.key('s')
        t.wait('Enter starts the stream')
        assert f':{port}' in t.screen(), t.screen()
        t.key('\r')
        t.wait('Streaming')
        t.key('q')
        t.gone()
        t.close()
        source.kill()
        source.wait()
        print(f'PASS the stream starts on the {name} port {port}', flush=True)
finally:
    for app in [*started, device.app]:
        if app.poll() is None:
            app.kill()
            app.wait()
