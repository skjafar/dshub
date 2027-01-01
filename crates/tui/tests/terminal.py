#!/usr/bin/env python3
"""Runs dshub-tui in a terminal on Linux, macOS or Windows, as a person does.

Usage: terminal.py PROGRAM

The script is the terminal (a pseudo-terminal, or a pseudo console on Windows)
and also the device, which listens only on 127.0.0.1. It connects, uses the
keys, writes a value, and ends the program in each possible way during a
recording. The GitHub workflow uses it. On Windows the program always uses the
data folder of the user, so there the script runs only on a build computer.
"""
import os, re, select, signal, socket, struct, subprocess, sys, tempfile, threading, time
from pathlib import Path

WINDOWS = sys.platform == 'win32'
WIDTH, HEIGHT = 100, 30
F1, ESC, DOWN = '\x1bOP', '\x1b', '\x1b[B'


class Picture:
    """The cells of the screen. It obeys the sequences that move the cursor."""
    def __init__(self, reply):
        self.reply, self.cells, self.x, self.y, self.rest, self.last = reply, {}, 0, 0, '', ' '

    def feed(self, text):
        text = self.rest + text
        self.rest = ''
        while text:
            if text[0] != '\x1b':
                self.put(text[0])
                text = text[1:]
                continue
            m = re.match(r'\x1b(?:\[([?>=0-9;]*)[ -/]*([@-~])|\][^\x07\x1b]*(?:\x07|\x1b\\)|[()][A-Z0-9]|[=>78MDEHc])', text)
            if not m:
                if len(text) < 400:
                    self.rest = text
                    return
                text = text[1:]
                continue
            text = text[m.end():]
            if m[2]:
                self.sequence(m[1], m[2])

    def put(self, c):
        if c == '\r':
            self.x = 0
        elif c == '\n':
            self.y += 1
        elif c == '\b':
            self.x = max(0, self.x - 1)
        elif c >= ' ':
            # A pseudo console sends no line end after a full line.
            if self.x >= WIDTH:
                self.x, self.y = 0, self.y + 1
            self.cells[self.x, self.y] = self.last = c
            self.x += 1

    def sequence(self, p, kind):
        numbers = [int(n) if n.isdigit() else 0 for n in p.split(';')] + [0]
        n = max(1, numbers[0])
        if kind in 'Hf':
            self.y, self.x = n - 1, max(1, numbers[1]) - 1
        elif kind == 'G':
            self.x = n - 1
        elif kind == 'd':
            self.y = n - 1
        elif kind == 'A':
            self.y -= n
        elif kind == 'B':
            self.y += n
        elif kind == 'C':
            self.x += n
        elif kind == 'D':
            self.x -= n
        elif kind == 'J':
            after = lambda x, y: (y, x) >= (self.y, self.x)
            self.cells = {} if numbers[0] >= 2 else {k: c for k, c in self.cells.items() if after(*k) == (numbers[0] == 1)}
        elif kind == 'b':
            for _ in range(n):
                self.put(self.last)
        elif kind == 'K':
            self.erase(self.x, WIDTH)
        elif kind == 'X':
            self.erase(self.x, self.x + n)
        elif kind == 'n' and p == '5':
            self.reply('\x1b[0n')
        elif kind == 'n' and p == '6':
            self.reply(f'\x1b[{self.y + 1};{min(self.x, WIDTH - 1) + 1}R')
        elif kind == 'c' and p in ('', '0'):
            self.reply('\x1b[?62c')

    def erase(self, first, end):
        for x in range(first, end):
            self.cells.pop((x, self.y), None)

    def show(self):
        return '\n'.join(''.join(self.cells.get((x, y), ' ') for x in range(WIDTH)).rstrip() for y in range(HEIGHT))


# Starts the program, writes its exit code to a pipe, and stays. macOS closes
# the terminal for all when the first process of the session ends.
KEEPER = 'import os, signal, subprocess, sys; os.write(int(sys.argv[1]), b"%d" % subprocess.call(sys.argv[2:])); signal.pause()'


class UnixTerminal:
    def __init__(self, command, env, keep):
        import fcntl, pty, termios
        self.termios = termios
        self.master, self.slave = pty.openpty()
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack('HHHH', HEIGHT, WIDTH, 0, 0))
        self.before = termios.tcgetattr(self.slave)
        self.code, end = os.pipe() if keep else (None, None)
        if keep:
            command = [sys.executable, '-c', KEEPER, str(end), *command]
        self.app = subprocess.Popen(command, stdin=self.slave, stdout=self.slave, stderr=self.slave, env=env, start_new_session=True,
                                    pass_fds=[end] if keep else [], preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        if keep:
            os.close(end)

    def read(self):
        try:
            return os.read(self.master, 65536)
        except OSError:
            return b''

    def write(self, data):
        os.write(self.master, data)

    def close(self):
        """The window closes."""
        os.close(self.slave)
        os.close(self.master)

    def wait(self, seconds):
        if self.code is None:
            return self.app.wait(seconds)
        if not select.select([self.code], [], [], seconds)[0]:
            raise subprocess.TimeoutExpired('dshub-tui', seconds)
        return int(os.read(self.code, 20) or b'-1')

    def check_normal(self):
        assert self.termios.tcgetattr(self.slave) == self.before, 'the settings of the terminal are different'

    def kill(self):
        if self.app.poll() is None:
            os.killpg(self.app.pid, signal.SIGKILL)
            self.app.wait()


class WindowsTerminal:
    def __init__(self, command, _env, _keep):
        import ctypes
        from ctypes import wintypes as w
        self.c = ctypes
        self.k = k = ctypes.WinDLL('kernel32', use_last_error=True)

        class Size(ctypes.Structure):
            _fields_ = [('x', ctypes.c_short), ('y', ctypes.c_short)]

        class Startup(ctypes.Structure):
            _fields_ = [('cb', w.DWORD), ('reserved', w.LPWSTR), ('desktop', w.LPWSTR), ('title', w.LPWSTR),
                        *((n, w.DWORD) for n in ('x', 'y', 'xsize', 'ysize', 'xchars', 'ychars', 'fill', 'flags')),
                        ('show', w.WORD), ('cb2', w.WORD), ('reserved2', ctypes.c_void_p),
                        ('stdin', w.HANDLE), ('stdout', w.HANDLE), ('stderr', w.HANDLE), ('attributes', ctypes.c_void_p)]

        class Process(ctypes.Structure):
            _fields_ = [('process', w.HANDLE), ('thread', w.HANDLE), ('pid', w.DWORD), ('tid', w.DWORD)]

        P, H = ctypes.POINTER, w.HANDLE
        for name, result, arguments in (
                ('CreatePipe', w.BOOL, [P(H), P(H), ctypes.c_void_p, w.DWORD]),
                ('CreatePseudoConsole', ctypes.c_long, [Size, H, H, w.DWORD, P(H)]),
                ('ClosePseudoConsole', None, [H]),
                ('InitializeProcThreadAttributeList', w.BOOL, [ctypes.c_void_p, w.DWORD, w.DWORD, P(ctypes.c_size_t)]),
                ('UpdateProcThreadAttribute', w.BOOL, [ctypes.c_void_p, w.DWORD, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t,
                                                       ctypes.c_void_p, ctypes.c_void_p]),
                ('CreateProcessW', w.BOOL, [w.LPCWSTR, w.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, w.BOOL, w.DWORD, ctypes.c_void_p,
                                            w.LPCWSTR, P(Startup), P(Process)]),
                ('ReadFile', w.BOOL, [H, ctypes.c_void_p, w.DWORD, P(w.DWORD), ctypes.c_void_p]),
                ('WriteFile', w.BOOL, [H, ctypes.c_void_p, w.DWORD, P(w.DWORD), ctypes.c_void_p]),
                ('WaitForSingleObject', w.DWORD, [H, w.DWORD]),
                ('GetExitCodeProcess', w.BOOL, [H, P(w.DWORD)]),
                ('TerminateProcess', w.BOOL, [H, w.UINT]),
                ('CloseHandle', w.BOOL, [H])):
            function = getattr(k, name)
            function.restype, function.argtypes = result, arguments
        input_end, self.input, self.output, output_end = H(), H(), H(), H()
        self.ok(k.CreatePipe(ctypes.byref(input_end), ctypes.byref(self.input), None, 0))
        self.ok(k.CreatePipe(ctypes.byref(self.output), ctypes.byref(output_end), None, 0))
        self.console = H()
        result = k.CreatePseudoConsole(Size(WIDTH, HEIGHT), input_end, output_end, 0, ctypes.byref(self.console))
        assert result == 0, f'CreatePseudoConsole: {result:#x}'
        size = ctypes.c_size_t()
        k.InitializeProcThreadAttributeList(None, 1, 0, ctypes.byref(size))
        attributes = ctypes.create_string_buffer(size.value)
        self.ok(k.InitializeProcThreadAttributeList(attributes, 1, 0, ctypes.byref(size)))
        PSEUDO_CONSOLE = 0x20016
        self.ok(k.UpdateProcThreadAttribute(attributes, 0, PSEUDO_CONSOLE, self.console, ctypes.sizeof(H), None, None))
        # With empty standard handles, the program uses the new console and not
        # the output of this script.
        USE_HANDLES, EXTENDED_STARTUP = 0x100, 0x80000
        startup = Startup(cb=ctypes.sizeof(Startup), flags=USE_HANDLES, attributes=ctypes.addressof(attributes))
        process = Process()
        line = ctypes.create_unicode_buffer(subprocess.list2cmdline(command))
        self.ok(k.CreateProcessW(None, line, None, None, False, EXTENDED_STARTUP, None, None, ctypes.byref(startup), ctypes.byref(process)))
        self.process = process.process
        for handle in (input_end, output_end, process.thread):
            k.CloseHandle(handle)

    def ok(self, result):
        if not result:
            raise self.c.WinError(self.c.get_last_error())

    def read(self):
        buffer, count = self.c.create_string_buffer(65536), self.c.c_ulong()
        if not self.k.ReadFile(self.output, buffer, len(buffer), self.c.byref(count), None):
            return b''
        return buffer.raw[:count.value]

    def write(self, data):
        self.ok(self.k.WriteFile(self.input, data, len(data), self.c.byref(self.c.c_ulong()), None))

    def close(self):
        """The window closes: each program in it gets CTRL_CLOSE_EVENT."""
        self.k.ClosePseudoConsole(self.console)

    def wait(self, seconds):
        if self.k.WaitForSingleObject(self.process, int(seconds * 1000)):
            raise subprocess.TimeoutExpired('dshub-tui', seconds)
        code = self.c.c_ulong()
        self.ok(self.k.GetExitCodeProcess(self.process, self.c.byref(code)))
        return code.value

    def check_normal(self):
        pass

    def kill(self):
        self.k.TerminateProcess(self.process, 9)


class Device(threading.Thread):
    """A device with registers, on a free port of 127.0.0.1."""
    def __init__(self, udp=False):
        super().__init__(daemon=True)
        self.udp = udp
        self.server = socket.socket(type=socket.SOCK_DGRAM) if udp else socket.create_server(('127.0.0.1', 0))
        if udp:
            self.server.bind(('127.0.0.1', 0))
        self.address = '127.0.0.1:%d' % self.server.getsockname()[1]
        self.values, self.changes, self.control, self.closed = {13: 6000}, [], 0, threading.Event()
        self.start()

    def run(self):
        while self.udp:
            try:
                data, client = self.server.recvfrom(64)
            except ConnectionResetError:
                continue  # Windows tells here that the client is gone.
            if len(data) == 8:
                self.server.sendto(self.reply(*struct.unpack('<HHi', data)), client)
        while True:
            client, _ = self.server.accept()
            self.control = 0
            self.closed.clear()
            try:
                while len(data := self.receive(client)) == 8:
                    client.sendall(self.reply(*struct.unpack('<HHi', data)))
            except OSError:
                pass
            client.close()
            self.closed.set()

    def receive(self, client):
        data = b''
        while len(data) < 8 and (part := client.recv(8 - len(data))):
            data += part
        return data

    def reply(self, kind, address, value):
        if kind in (1, 3, 6):
            value = self.control if (kind, address) == (6, 2) else self.values.get(address, 0)
            return struct.pack('<hHi', 1 if kind == 6 else kind, address, value)
        self.changes.append((kind, address, value))
        if kind == 5:
            # As datastream library 0.5: the owner is 1 for TCP and 2 for UDP.
            self.control = (2 if self.udp else 1) if value else 0
            return struct.pack('<hHi', 5, address, 0)
        self.values[address] = value
        return struct.pack('<hHi', kind, address, value)


class Tui:
    def __init__(self, *arguments, keep=False):
        self.lock = threading.Lock()
        self.picture = Picture(self.reply)
        env = dict(os.environ, TERM='xterm-256color', XDG_DATA_HOME=FOLDER, HOME=FOLDER)
        self.terminal = (WindowsTerminal if WINDOWS else UnixTerminal)([PROGRAM, *arguments], env, keep)
        started.append(self.terminal)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        import codecs
        decoder = codecs.getincrementaldecoder('utf-8')('replace')
        while data := self.terminal.read():
            with self.lock:
                self.picture.feed(decoder.decode(data))

    def reply(self, text):
        try:
            self.terminal.write(text.encode())
        except OSError:
            pass  # The window is closed.

    def screen(self):
        with self.lock:
            return self.picture.show()

    def wait(self, text, seconds=10, there=True):
        begin = time.time()
        while time.time() - begin < seconds:
            if (text in self.screen()) == there:
                return time.time() - begin
            time.sleep(.01)
        raise AssertionError(f'"{text}" {"did not come" if there else "did not go"} in {seconds} s:\n{self.screen()}')

    def key(self, *keys):
        for k in keys:
            for part in ([k] if k.startswith(ESC) else k):
                self.terminal.write(part.encode())
                time.sleep(.05)


def recordings():
    base = Path(os.environ['APPDATA'], 'DSHub/data') if WINDOWS else Path(FOLDER, 'Library/Application Support/DSHub') \
        if sys.platform == 'darwin' else Path(FOLDER, 'dshub')
    return set(base.glob('recordings/recording-*.csv'))


def connect(device, keep=False):
    t = Tui(device.address, *(['--udp'] if device.udp else []), '--profile', 'CNC Motor Controller', keep=keep)
    t.wait('Connected', 20)
    t.wait('JOG_DISTANCE')
    return t


def check_reader(_):
    """The screen reader of this script, with full lines as on Windows."""
    lines = ['a' * WIDTH, 'b' * WIDTH, 'short', 'c' * WIDTH, 'end']
    p = Picture(None)
    p.feed('\x1b[H' + ''.join(x if len(x) == WIDTH else x + '\x1b[K\r\n' for x in lines))
    assert p.show().rstrip().split('\n') == lines, p.show()
    # The same lines with a place for each one, and then a part is erased.
    p = Picture(None)
    p.feed(''.join(f'\x1b[{y + 1};1H{x}' for y, x in enumerate(lines)) + '\x1b[3;3H\x1b[J' + 'x\x1b[2b')
    assert p.show().rstrip().split('\n') == [*lines[:2], 'shxxx'], p.show()


def check_keys(device):
    """The views, and the Esc key, which must act with no other key after it."""
    t = connect(device, keep=True)
    for key, name in (('2', 'MOTOR_X_MAX_VEL'), ('4', 'E_STOP'), ('6', 'CNC · Operator'), ('7', 'Stream'), ('1', 'JOG_DISTANCE')):
        t.key(key)
        t.wait(name)
    t.key(DOWN, DOWN, F1)
    t.wait('Esc Close')
    time.sleep(.3)
    t.key(ESC)
    after = t.wait('Esc Close', 3, there=False)
    print(f'   Esc after {after * 1000:.0f} ms')
    t.key('q')
    assert t.terminal.wait(5) == 0
    t.terminal.check_normal()


def check_write(device):
    """No write without Control and a dialog. Then one write."""
    t = connect(device)
    t.key('/', *'SPINDLE_SPEED', '\r')
    t.wait('Find: SPINDLE_SPEED')
    t.key('\r')
    t.wait('Take Control first')
    t.key('\r', 'c')
    t.wait('Take Control of')
    assert device.changes == [], device.changes
    t.key('\r')
    t.wait('Control held')
    t.key('\r', '7500')
    assert len(device.changes) == 1, device.changes
    t.key('\r')
    t.wait('7500 RPM: the device confirmed the write')
    assert device.changes[1:] == [(2, 13, 7500)], device.changes
    t.key('q')
    assert t.terminal.wait(5) == 0


def check_control_ends(_):
    """A closed window releases Control. On UDP nothing else ends it."""
    for udp in (False, True):
        device = Device(udp)
        t = connect(device)
        t.key('c')
        t.wait('Take Control of')
        t.key('\r')
        t.wait('Control held')
        t.terminal.close()
        code = t.terminal.wait(6)
        end = time.time() + 2
        while device.control and time.time() < end:
            time.sleep(.01)
        print(f'   {"UDP" if udp else "TCP"}: exit code {code}, requests for Control {device.changes}', flush=True)
        take = (5, 0, 2 if udp else 1)
        assert code == 1 and device.changes == [take, (5, 0, 0)], 'Control is not released'


def check_end(device):
    """Each way to end during a recording gives a complete file."""
    ways = ['q', 'the window closes'] + ([] if WINDOWS else ['SIGTERM', 'SIGINT', 'SIGHUP'])
    failed = []
    for way in ways:
        before = recordings()
        t = connect(device)
        t.key('r')
        t.wait('● Recording')
        time.sleep(1.5)
        begin = time.time()
        if way == 'q':
            t.key('q')
            t.wait('A recording is in progress')
            t.key('\r')
        elif way == 'the window closes':
            t.terminal.close()
        else:
            t.terminal.app.send_signal(getattr(signal, way))
        code = t.terminal.wait(6)
        seconds = time.time() - begin
        new = recordings() - before
        text = new.pop().read_text(encoding='utf-8') if new else ''
        samples = len(text.splitlines()) - 1
        complete = text.endswith('\n') and len({line.count(',') for line in text.splitlines()}) == 1
        device_free = device.closed.wait(3)
        good = code == (0 if way == 'q' else 1) and complete and samples >= 15 and device_free
        print(f'   {"" if good else "FAILED "}{way}: exit code {code}, {seconds:.2f} s, {samples} samples, '
              f'file {"complete" if complete else "NOT complete"}, device {"free" if device_free else "NOT free"}', flush=True)
        if not good:
            failed.append(way)
    assert not failed, failed


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    if WINDOWS and not os.environ.get('CI'):
        sys.exit('On Windows this script uses the data folder of the user. Run it only on a build computer.')
    PROGRAM, started, failed = os.path.abspath(sys.argv[1]), [], 0
    with tempfile.TemporaryDirectory(prefix='dshub-tui-', ignore_cleanup_errors=True) as FOLDER:
        for check in (check_reader, check_keys, check_write, check_control_ends, check_end):
            begin = time.time()
            try:
                check(Device())
                print(f'PASS {check.__name__[6:]} ({time.time() - begin:.1f} s)', flush=True)
            except (AssertionError, OSError, subprocess.TimeoutExpired) as e:
                failed += 1
                print(f'FAIL {check.__name__[6:]}: {e}', flush=True)
            for terminal in started:
                terminal.kill()
            started.clear()
    sys.exit(1 if failed else 0)
