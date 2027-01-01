#!/usr/bin/env python3
"""T15: T1, T2, T4, T5 and T9 on a real device with datastream library 0.5.

Usage: board.py scan [PORT]             only the discovery request
       board.py IP DSHUB_TUI            the test (approximately 1 minute)
       board.py --emulator DSHUB_TUI [STREAM_DEVICE]   the same test, isolated

CAUTION: ask the user before each run on a device. The outputs must be off.
It takes and releases Control, and receives a stream for 10 s. It sends no
register write, no parameter write and no command. It stops at the first error,
and it does not start if an interface has Control.
"""
import json, os, re, socket, struct, subprocess, sys, time
from pathlib import Path

MAGIC = 0xDEADBEEF


def scan(port=22011):
    """Discovery on each network, as DSHub does it."""
    found = {}
    for link in json.loads(subprocess.check_output(['ip', '-j', '-4', 'addr'])):
        for a in link['addr_info']:
            if 'broadcast' not in a or link['operstate'] == 'DOWN':
                continue
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
                s.bind((a['local'], 0))
                s.settimeout(.3)
                for _ in range(3):
                    s.sendto(struct.pack('<IB', MAGIC, 1), (a['broadcast'], port))
                    time.sleep(.2)
                end = time.time() + 3
                while time.time() < end:
                    try:
                        d, peer = s.recvfrom(200)
                    except socket.timeout:
                        continue
                    if len(d) == 44:
                        found[peer[0]] = dict(
                            type=d[5], firmware=hex(struct.unpack_from('<H', d, 6)[0]),
                            tcp=struct.unpack_from('<H', d, 16)[0], udp=struct.unpack_from('<H', d, 18)[0],
                            name=d[28:44].split(b'\0')[0].decode('ascii', 'replace'))
    return found


if sys.argv[1] == 'scan':
    port = int((sys.argv[2:] or ['22011'])[0])
    print(f'UDP {port}:', scan(port) or 'no device replied')
    sys.exit()

sys.path.insert(0, str(next(p for p in Path(__file__).resolve().parents if p.name == 'specs') / 'tui/scripts'))
EMULATOR = sys.argv[1] == '--emulator'
TARGET, PROGRAM, SOURCE = (sys.argv[1:] + [None])[:3]
if not EMULATOR:
    # tui_check.py isolates the network. A real device needs the normal one.
    os.environ['ISOLATED'] = '1'
import tui_check
from tui_check import Emulator, Tui, started

tui_check.PROGRAM = os.path.abspath(PROGRAM)
IP = '127.0.0.1' if EMULATOR else TARGET


def owner():
    """Reads CONTROL_INTERFACE. This is a read, from a different UDP client."""
    for _ in range(3):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.settimeout(1)
            s.connect((IP, 22011))
            s.send(struct.pack('<HHi', 6, 2, 0))
            try:
                return struct.unpack('<hHi', s.recv(8))[2]
            except socket.timeout:
                pass
    raise AssertionError('no reply to a read of the owner')


def passed(text):
    print('PASS', text, flush=True)


def take(t, own):
    t.key('C')
    t.wait('Take Control of')
    t.key('\r')
    t.wait('Control held')
    time.sleep(1.5)     # the regular reading of the owner agrees
    assert owner() == own and 'Control held' in t.screen(), (owner(), t.screen())


device = Emulator() if EMULATOR else None
try:
    now = owner()
    assert now == 0, f'interface {now} has Control: stopped before the first change'
    # T1. Without an address, the Connect view scans.
    if not EMULATOR:
        t = Tui(profile=False)
        # A firewall of this computer can drop the replies to a broadcast.
        try:
            t.wait(IP, 10)
            passed('T1: the scan of dshub-tui finds the device')
        except AssertionError:
            print('FAIL T1: the scan of dshub-tui does not find the device', flush=True)
        t.key('\x1b')
        time.sleep(.5)      # else the terminal reads Alt+Q
        t.key('q')
        t.gone()
        t.close()
    for udp in (False, True):
        kind, port, own = ('UDP', 22011, 2) if udp else ('TCP', 22009, 1)
        options = ['--udp'] if udp else []
        # T2, T5
        t = Tui(IP, *options, profile=False)
        t.wait('Connected')
        t.wait(f'{IP}:{port} {kind}')
        t.wait('Control: nobody')
        passed(f'T2 {kind}: an address with no port uses {port}')
        take(t, own)
        t.key('C')
        t.wait('Release Control of')
        t.key('\r')
        t.wait('Control released')
        t.wait('Control: nobody')
        assert owner() == 0
        take(t, own)
        passed(f'T5 {kind}: take, release and take again')
        # T9
        start = time.time()
        t.key('q')
        assert t.gone() == 0
        seconds = time.time() - start
        t.close()
        time.sleep(.3)
        assert owner() == 0, owner()
        passed(f'T9 {kind}: the end releases Control ({seconds * 1000:.0f} ms)')
    # T4
    if not EMULATOR or SOURCE:
        if EMULATOR:
            started.append(subprocess.Popen([os.path.abspath(SOURCE), '22012'], stdin=subprocess.PIPE,
                                            stdout=subprocess.DEVNULL))
            time.sleep(.4)
        t = Tui(IP, profile=False, size=(200, 60))
        t.wait('Connected')
        t.key('7')
        t.wait('S starts a stream')
        t.key('s')
        t.wait('Enter starts the stream')
        assert f'{IP}:22012' in t.screen(), t.screen()
        t.key('\r')
        t.wait('Streaming')
        time.sleep(10)
        lines = [l.strip() for l in t.screen().splitlines() if re.search('lost|skipped|dropped', l)]
        t.key('s')
        time.sleep(.5)
        t.key('q')
        t.gone()
        t.close()
        passed('T4: the stream starts on 22012. After 10 s:')
        print('    ' + '\n    '.join(lines))
    assert owner() == 0
    passed('nobody has Control at the end')
finally:
    for app in [*started, *([device.app] if device else [])]:
        if app.poll() is None:
            app.terminate()
            app.wait()
