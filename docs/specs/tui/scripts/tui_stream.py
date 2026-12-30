#!/usr/bin/env python3
"""T5, T8 and T9 for the Stream view, with the real program and test device.

Usage: tui_stream.py PROGRAM STREAM_DEVICE NAME [NAME...]

  look [WIDTHxHEIGHT]   show the start dialog and the view
  view                  start, pause, zoom, channels, losses, stop
  busy                  a second program does not take the stream
  end                   T5: each end of the program with a stream and a recording
  stall [SECONDS]       T8: the terminal does not read (default: 60 s)
  load [SECONDS] [csv]  T9: 16 channels at 48 kHz with a recording (default: 60 s)

The device is `examples/stream_device.rs` (16 channels at 48 kHz). A relay is
between the program and the device, and records each request; only `load` has a
direct connection. All of it is in a network namespace that has only the local
interface, so no packet goes to the network.
"""
import os, re, signal, socket, subprocess, sys, threading, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
from tui_check import Tui, started  # it also makes the network namespace
sys.path.insert(0, str(next(p for p in HERE.parents if p.name == 'specs') / 'scripts'))
from check_raw import check_raw

DEVICE = os.path.abspath(sys.argv[2])
KINDS = {1: 'DESCRIBE', 2: 'SUBSCRIBE', 3: 'RENEW', 4: 'UNSUBSCRIBE', 5: 'STATUS'}
PORT, RELAY = 23700, 23710


class Board:
    def __init__(self, port=PORT):
        self.app = subprocess.Popen([DEVICE, str(port)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
        started.append(self.app)
        time.sleep(.4)

    def tell(self, command):
        self.app.stdin.write(command + '\n')
        self.app.stdin.flush()

    def stop(self):
        self.app.kill()
        self.app.wait()


class Relay(threading.Thread):
    """Records the kind of each request that a program sends to the device."""

    def __init__(self):
        super().__init__(daemon=True)
        self.requests = []
        self.front = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.front.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1 << 20)
        self.front.bind(('127.0.0.1', RELAY))
        self.clients = {}
        self.start()

    def run(self):
        while True:
            data, client = self.front.recvfrom(2048)
            self.requests.append((time.time(), client[1], KINDS.get(data[5], data[5])))
            if client not in self.clients:
                s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
                s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
                s.connect(('127.0.0.1', PORT))
                self.clients[client] = s
                threading.Thread(target=self.back, args=(s, client), daemon=True).start()
            self.clients[client].send(data)

    def back(self, s, client):
        while True:
            try:
                self.front.sendto(s.recv(2048), client)
            except OSError:
                pass

    def kinds(self):
        return [r[2] for r in self.requests]


def devices():
    """A new device, and the relay with an empty record."""
    global relay
    relay = globals().get('relay') or Relay()
    relay.requests.clear()
    return Board(), relay


def start(port=RELAY, *args, record='', **more):
    """A program with a stream. `record`: raw or csv."""
    t = Tui('127.0.0.1:3999', *args, profile=False, **more)
    t.wait('7 Str')
    t.key('7')
    t.wait('S starts a stream')
    t.key('s')
    t.wait('Start a stream')
    t.key('\x15', f'127.0.0.1:{port}', '\r')
    t.wait('Enter starts the stream')
    t.key('\r')
    t.wait('Streaming')
    if record:
        t.key('f')
        t.wait('Record the stream')
        t.key(*(['\x1b[B'] if record == 'csv' else []), '\r')
        t.wait('● Recording 0:')
    return t


def files(t):
    return sorted(Path(t.data.name).glob('dshub/recordings/stream-*'))


def usage(app):
    """Processor time in seconds, and memory in MB."""
    tasks = Path(f'/proc/{app.pid}/task').iterdir()
    cpu = sum(int((task / 'schedstat').read_text().split()[0]) for task in tasks) / 1e9
    memory = re.search(r'VmRSS:\s+(\d+)', Path(f'/proc/{app.pid}/status').read_text())
    return cpu, int(memory[1]) / 1024


def look(size='100x30'):
    board, relay = devices()
    t = Tui('127.0.0.1:3999', profile=False, size=tuple(map(int, size.split('x'))))
    t.wait('7 Str')
    t.key('7')
    t.key('s')
    t.key('\x15', f'127.0.0.1:{RELAY}', '\r')
    t.wait('Enter starts the stream')
    print(t.screen())
    t.key('\r')
    t.wait('Streaming')
    time.sleep(1.5)
    board.tell('lose 3')
    time.sleep(.3)
    t.key(' ')
    time.sleep(.5)
    print(t.screen())
    t.key('\x1b[6~')
    time.sleep(.5)
    print(t.screen())
    t.key('q')
    t.gone()
    t.close()
    board.stop()


def view():
    """The keys of the view, the losses, and what the device gets."""
    board, relay = devices()
    t = start(record='raw')
    assert relay.kinds().count('SUBSCRIBE') == 1, relay.kinds()
    board.tell('gap 480')
    t.wait('480 frames that the device skipped')
    t.wait('skipped 480')
    board.tell('lose 5')
    t.wait('in 5 lost packets')
    t.wait('2 losses')
    for key, text in (('+', '100 ms'), ('+', '10 ms'), ('-', '100 ms'), ('-', '1 s'), ('-', '3 s')):
        t.key(key)
        t.wait(f'Stream  {text} ')
    t.key(' ')
    t.wait('Paused')
    # The last column becomes complete, and the picture arrives.
    time.sleep(1)
    still = t.screen().split('kHz')[1].splitlines()[2:20]
    time.sleep(1.5)
    now = t.screen().split('kHz')[1].splitlines()[2:20]
    changed = [f'{a}\n{b}' for a, b in zip(still, now) if a[12:80] != b[12:80]]
    assert not changed, 'a paused picture moves:\n' + '\n'.join(changed)
    t.key('\x1b[D')
    t.key('\x1b[F')
    t.wait(' live ')
    t.key('x')
    t.wait('Channels of the stream')
    t.key(' ', '\r')
    t.wait('1 ADC1')
    # Other views show the stream, and it continues.
    t.key('8')
    t.wait('● Stream')
    before = relay.kinds().count('RENEW')
    time.sleep(2.2)
    assert relay.kinds().count('RENEW') > before, 'no renewal in another view'
    t.key('7')
    board.tell('freeze')
    t.wait('No data: source frozen', 5)
    board.tell('run')
    t.wait('✔ Streaming')
    t.key('s')
    t.wait('Stopped')
    t.wait('Recorded stream-')
    assert relay.kinds().count('UNSUBSCRIBE') >= 1
    count = len(relay.requests)
    time.sleep(2)
    assert len(relay.requests) == count, 'requests after the stop'
    packets, frames, lost, gaps = check_raw(files(t)[0])
    assert lost == 5 and gaps >= 480, (packets, frames, lost, gaps)
    t.key('q')
    assert t.gone() == 0
    t.is_normal()
    t.close()
    board.stop()


def busy():
    """R9: a program does not take the stream of another one."""
    board, relay = devices()
    first = start(record='raw')
    second = Tui('127.0.0.1:3999', profile=False)
    second.wait('7 Str')
    second.key('7', 's')
    second.key('\x15', f'127.0.0.1:{RELAY}', '\r')
    second.wait('Enter starts the stream')
    begin = time.time()
    second.key('\r')
    second.wait('Another host uses the stream')
    time.sleep(5)
    ports = {r[1] for r in relay.requests if r[2] == 'SUBSCRIBE' and r[0] >= begin - .1}
    tries = [r for r in relay.requests if r[2] == 'SUBSCRIBE' and r[1] in ports]
    assert len(tries) == 1, f'the second program asked {len(tries)} times'
    second.key('q')
    second.gone()
    second.close()
    assert 'Streaming' in first.screen()
    first.key('s')
    first.wait('Recorded stream-')
    packets, frames, lost, gaps = check_raw(files(first)[0])
    assert lost == gaps == 0, (packets, frames, lost, gaps)
    first.key('q')
    first.gone()
    first.close()
    board.stop()


def end():
    """T5 with a stream and a recording, for each way to end."""
    board, relay = devices()
    for how in ('q', 'ctrl-c', 'SIGTERM', 'SIGINT', 'SIGHUP', 'terminal gone'):
        for form in ('raw', 'csv'):
            relay.requests.clear()
            t = start(record=form)
            time.sleep(1)
            begin = time.time()
            if how == 'q':
                t.key('q')
                t.wait('A recording is in progress')
                t.key('\r')
            elif how == 'ctrl-c':
                t.key('\x03', '\x03')
            elif how == 'terminal gone':
                os.close(t.slave)
                os.close(t.master)
            else:
                t.app.send_signal(getattr(signal, how))
            code = t.gone(12)
            length = time.time() - begin
            assert code == (0 if how in ('q', 'ctrl-c') else 1), code
            if how != 'terminal gone':
                t.is_normal()
            stops = [r[0] - begin for r in relay.requests if r[2] == 'UNSUBSCRIBE']
            assert stops, 'the device got no UNSUBSCRIBE'
            file = files(t)[0]
            if form == 'raw':
                packets, frames, lost, gaps = check_raw(file)
                assert lost == gaps == 0 and frames > 40000, (frames, lost, gaps)
            else:
                text = file.read_text()
                rows = text.splitlines()
                assert text.endswith('\n') and len({r.count(',') for r in rows}) == 1, 'an incomplete line'
                index = [int(r[:r.index(',')]) for r in rows[1:]]
                frames = len(index)
                assert frames > 40000 and index == list(range(index[0], index[0] + frames)), 'a frame is missing'
            t.close()
            print(f'   {how}, {form}: exit code {code}, UNSUBSCRIBE after {stops[0]:.2f} s, end after '
                  f'{length:.2f} s, {frames} frames in the file, 0 missing', flush=True)
    board.stop()


def stall(seconds=60):
    """T8: the terminal does not read. The stream and the recording continue."""
    seconds = float(seconds)
    board, relay = devices()
    t = start(record='raw')
    time.sleep(1)
    _, memory = usage(t.app)
    t.reading = False
    begin = time.time()
    time.sleep(seconds)
    renewals = [r[0] for r in relay.requests if r[2] == 'RENEW' and r[0] > begin]
    longest = max(b - a for a, b in zip([begin, *renewals], renewals))
    _, after = usage(t.app)
    t.reading = True
    t.wait(' live ', 10)
    assert relay.kinds().count('SUBSCRIBE') == 1, 'the stream started again'
    t.key('s')
    t.wait('Recorded stream-')
    packets, frames, lost, gaps = check_raw(files(t)[0])
    print(f'   {seconds:.0f} s with no read: {frames} frames, lost {lost} packets, missing {gaps} frames, '
          f'{len(renewals)} renewals, the longest time between two {longest:.2f} s, '
          f'memory {memory:.1f} -> {after:.1f} MB', flush=True)
    assert lost == gaps == 0 and frames > seconds * 48000
    t.key('q')
    t.gone()
    t.close()
    board.stop()


def load(seconds=60, form='raw'):
    """T9. No relay: its own losses would count."""
    seconds = float(seconds)
    board = Board()
    t = start(port=PORT, record=form)
    begin, (used, _) = time.time(), usage(t.app)
    print('   time s | CPU % | memory MB | file MB | lost packets | computer: free MB', flush=True)
    last, before = begin, used
    while last - begin < seconds:
        time.sleep(min(max(5, seconds / 10), max(.1, begin + seconds - last)))
        now, (cpu, memory) = time.time(), usage(t.app)
        size = sum(f.stat().st_size for f in files(t)) / 1e6
        lost_now = re.search(r'lost (\d+)', t.screen())
        free = int(re.search(r'MemAvailable:\s+(\d+)', Path('/proc/meminfo').read_text())[1]) / 1024
        print(f'   {now - begin:6.0f} | {(cpu - before) / (now - last) * 100:5.1f} | {memory:9.1f} | {size:7.0f} | {lost_now[1] if lost_now else "?":>12} | {free:7.0f}', flush=True)
        last, before = now, cpu
    total = (before - used) / (last - begin) * 100
    t.key('s')
    t.wait('Recorded stream-', 15)
    if form == 'raw':
        packets, frames, lost, gaps = check_raw(files(t)[0])
        print(f'   CPU {total:.1f} %, {packets} packets, {frames} frames, lost {lost} packets, missing {gaps} frames', flush=True)
        assert lost == gaps == 0
    else:
        frames = sum(1 for _ in files(t)[0].open('rb')) - 1
        print(f'   CPU {total:.1f} %, {frames} rows', flush=True)
    assert 'lost 0  skipped 0' in t.screen(), t.screen()
    assert total <= 60, total
    t.key('q')
    t.gone()
    t.close()
    board.stop()


if __name__ == '__main__':
    names, checks = sys.argv[3:], [n for n in ('look', 'view', 'busy', 'end', 'stall', 'load')]
    failed = 0
    while names:
        name, values = names.pop(0), []
        while names and names[0] not in checks:
            values.append(names.pop(0))
        begin = time.time()
        try:
            globals()[name](*values)
            print(f'PASS {name} ({time.time() - begin:.1f} s)', flush=True)
        except (AssertionError, subprocess.TimeoutExpired) as e:
            failed += 1
            print(f'FAIL {name}: {e}', flush=True)
        for app in started:
            if app.poll() is None:
                app.kill()
                app.wait()
    sys.exit(1 if failed else 0)
