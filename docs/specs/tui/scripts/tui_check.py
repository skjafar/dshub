#!/usr/bin/env python3
"""T3 and T5: safety and the end of dshub-tui, with the real program.

Usage: tui_check.py [--emulator] PROGRAM [NAME...]     (--emulator needs the rig)

The program runs in a pseudo-terminal. This script is the terminal: it keeps the
screen, answers status requests and types keys. The devices are the emulator and
a test device on 127.0.0.1:3009, which records each packet and can refuse, stay
silent or disconnect. With --emulator, the record of the emulator shows what the
program sent. All of it is in a network namespace that has only the local
interface, so no packet goes to the network. Each check runs alone; the names of
the checks are the functions that start with "check_".
"""
import fcntl, json, os, pty, re, signal, socket, struct, subprocess, sys, tempfile, termios, threading, time
from pathlib import Path
from tui_screen import Screen

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rnm', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

EMULATOR = '--emulator' in sys.argv and not sys.argv.remove('--emulator')
PROGRAM = os.path.abspath(sys.argv[1])
started = []
TERM = 'xterm-256color'
READS, WRITES = (1, 3, 6), (0, 2, 4, 5, 7)


def listens(port):
    try:
        socket.create_connection(('127.0.0.1', port), .5).close()
        return True
    except OSError:
        return False


class Emulator:
    """The emulator, with the functions of `Device` that the checks use."""
    address, value, name = '127.0.0.1', '0', '127.0.0.1'

    def __init__(self):
        assert not listens(22009), 'the port is not free'
        self.lines, self.first, self.mode = [], 0, 'normal'
        self.start()

    def start(self):
        self.app = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        threading.Thread(target=lambda out: self.lines.extend(iter(out.readline, '')), args=(self.app.stdout,),
                         daemon=True).start()
        end = time.time() + 5
        while time.time() < end and not any('TCP' in l and 'isten' in l for l in self.lines[-20:]):
            time.sleep(.05)
        time.sleep(.5)

    def changes(self):
        """What the emulator recorded, as the packets of `Device`."""
        time.sleep(.1)
        out = []
        for line in self.lines[self.first:]:
            if m := re.search(r'Write Register\[(\d+)\] = (-?\d+)', line):
                out.append((2, int(m[1]), int(m[2])))
            elif 'Take Control' in line:
                out.append((5, 0, 1))
            elif 'Release Control' in line:
                out.append((5, 0, 0))
            elif 'SYS_COMMAND' in line:
                code = 14 if 'E_STOP' in line else 65002 if 'RESET' in line else line
                out.append((0, code, 0))
            elif 'Write' in line or 'REJECTED' in line:
                out.append(line)
        return out

    def clear(self):
        self.first = len(self.lines)

    def drop(self, again=True):
        self.stop()

    def back(self):
        self.start()

    def stop(self):
        self.app.kill()
        self.app.wait()

    def takes_a_client(self, _):
        """A TCP client gets an answer: the emulator has one client at a time."""
        end = time.time() + 3
        while time.time() < end:
            try:
                with socket.create_connection(('127.0.0.1', 22009), 1) as c:
                    c.sendall(struct.pack('<HHi', 1, 0, 0))
                    c.settimeout(1)
                    if len(c.recv(8)) == 8:
                        return
            except OSError:
                pass
            time.sleep(.05)
        raise AssertionError('the emulator does not take the next client')


class Device(threading.Thread):
    """A device with registers. `mode`: normal, refuse or silent (for writes)."""
    address, value, name = '127.0.0.1:3009', '6000', '127.0.0.1'

    def __init__(self):
        super().__init__(daemon=True)
        self.server = socket.create_server(('127.0.0.1', 3009))
        self.packets, self.values, self.mode, self.control = [], {13: 6000}, 'normal', 0
        self.client, self.clients, self.open = None, 0, True
        self.start()

    def run(self):
        while True:
            client, _ = self.server.accept()
            if not self.open:
                client.close()
                continue
            self.client, self.clients = client, self.clients + 1
            try:
                while data := client.recv(8, socket.MSG_WAITALL):
                    client.sendall(self.reply(*struct.unpack('<HHi', data)))
            except OSError:
                pass
            client.close()
            self.client = None

    def reply(self, kind, address, value):
        self.packets.append((kind, address, value))
        if kind in READS:
            value = self.control if (kind, address) == (6, 2) else self.values.get(address, 0)
            return struct.pack('<hHi', {1: 1, 3: 3, 6: 1}[kind], address, value)
        if kind == 5:
            self.control = 1 if value else 0        # as datastream library 0.5
            return struct.pack('<hHi', 5, address, 0)
        if self.mode == 'silent':
            return b''
        if self.mode == 'refuse':
            return struct.pack('<hHi', -5, address, 0)
        if kind == 2:
            self.values[address] = value
        return struct.pack('<hHi', {0: 0, 2: 2, 4: 4}[kind], address, value)

    def changes(self):
        """The packets that change the device."""
        return [p for p in self.packets if p[0] in WRITES]

    def clear(self):
        self.packets.clear()

    def back(self):
        self.open = True

    def stop(self):
        pass

    def takes_a_client(self, clients):
        socket.create_connection(('127.0.0.1', 3009), 2).close()
        end = time.time() + 2
        while (self.client or self.clients == clients) and time.time() < end:
            time.sleep(.01)
        assert not self.client and self.clients == clients + 1, (self.clients, clients)

    def drop(self, again=True):
        self.open = again
        # As after a restart of the device. A device that keeps Control for TCP
        # gives it to the next TCP client, also in DSHub.
        self.control = 0
        if self.client:
            self.client.shutdown(socket.SHUT_RDWR)


class Tui:
    def __init__(self, *args, profile=True, size=(100, 30), disk=None):
        self.data = tempfile.TemporaryDirectory(prefix='dshub-tui-', ignore_cleanup_errors=True)
        if disk:
            subprocess.run(['mount', '-t', 'tmpfs', '-o', f'size={disk}', 'tmpfs', self.data.name], check=True)
            self.disk = self.data.name
        # The program must not change these files, also not the broken one.
        self.profiles = Path(self.data.name, 'dshub/profiles')
        self.profiles.mkdir(parents=True)
        (self.profiles / 'broken.json').write_text('{ not json')
        self.files = self.profile_files()
        self.width, self.height = size
        self.lock = threading.Lock()
        self.raw, self.reading = b'', True
        master, slave = pty.openpty()
        self.master = master
        self.terminal = Screen(*size, self.answer)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', self.height, self.width, 0, 0))
        self.before = termios.tcgetattr(slave)
        self.slave = slave
        env = dict(os.environ, TERM=TERM, XDG_DATA_HOME=self.data.name)
        args = [*args, *(['--profile', 'CNC Motor Controller'] if profile else [])]
        self.app = subprocess.Popen([PROGRAM, *args], stdin=slave, stdout=slave, stderr=slave, env=env,
                                    start_new_session=True, preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        started.append(self.app)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        while True:
            while not self.reading:
                time.sleep(.01)
            try:
                data = os.read(self.master, 65536)
            except OSError:
                return
            if not data:
                return
            with self.lock:
                self.raw += data
                self.terminal.feed(data)

    def answer(self, data):
        try:
            os.write(self.master, data)
        except OSError:
            pass

    def screen(self):
        with self.lock:
            return self.terminal.show()

    def wait(self, text, seconds=6):
        end = time.time() + seconds
        while time.time() < end:
            if text in self.screen():
                return
            time.sleep(.02)
        raise AssertionError(f'"{text}" did not come in {seconds} s:\n{self.screen()}')

    def key(self, *keys):
        for k in keys:
            # One key in each read, as a person types.
            for part in ([k] if k.startswith('\x1b') else k):
                os.write(self.master, part.encode())
                time.sleep(.03)

    def gone(self, seconds=4):
        code = self.app.wait(seconds)
        time.sleep(.1)
        return code

    def is_normal(self):
        """R10: the settings and the screen of the terminal are as before."""
        now = termios.tcgetattr(self.slave)
        assert now == self.before, 'the settings of the terminal are different'
        assert self.terminal.normal, 'the terminal shows the other screen'
        for off in (b'\x1b[?2004l', b'\x1b[?25h', b'\x1b[?1049l'):
            assert off in self.raw, off
        # No key or reply stays for the shell.
        left = struct.unpack('i', fcntl.ioctl(self.slave, termios.FIONREAD, b'\0' * 4))[0]
        assert left == 0, f'{left} characters stay for the shell'

    def recording(self):
        files = list(Path(self.data.name).glob('dshub/recordings/*.csv'))
        assert len(files) == 1, files
        text = files[0].read_text()
        assert text.endswith('\n'), 'the last line is not complete'
        lines = text.splitlines()
        assert len({l.count(',') for l in lines}) == 1, 'a line has a wrong number of columns'
        return len(lines) - 1

    def profile_files(self):
        return {f.name: (f.read_bytes(), f.stat().st_mtime_ns) for f in self.profiles.iterdir()}

    def close(self):
        self.reading = True
        assert self.profile_files() == self.files, 'a Profile file changed'
        if self.app.poll() is None:
            self.app.kill()
            self.app.wait()
        assert not self.terminal.unknown, f'unexpected output: {self.terminal.unknown}'


def select(t, name):
    t.key('/', *name, '\r')
    t.wait(f'Find: {name}')


def connect(device, *args, control=True, **more):
    t = Tui(device.address, *args, **more)
    t.wait('Connected')
    t.wait('JOG_DISTANCE')
    if control:
        t.key('C')
        t.wait('Take Control of')
        assert device.changes() == [], device.changes()
        t.key('\r')
        t.wait('Control held')
        assert device.changes() == [(5, 0, 1)], device.changes()
        device.clear()
    return t


def check_write_without_control(device):
    t = connect(device, control=False)
    select(t, 'SPINDLE_SPEED')
    t.key('\r')
    t.wait('Take Control first')
    t.key('4', '\r')
    t.wait('Take Control first')
    t.key('\r', '\t', '\r')
    time.sleep(.3)
    assert device.changes() == [], device.changes()
    return t


def check_confirmed_write(device):
    t = connect(device)
    select(t, 'SPINDLE_SPEED')
    t.key('\r', '7500')
    assert device.changes() == []
    t.key('\r')
    t.wait('✔ Confirmed')
    t.wait('SPINDLE_SPEED_SETPOINT = 7500 RPM: the device confirmed the write')
    t.wait('7500 RPM')
    assert device.changes() == [(2, 13, 7500)], device.changes()
    return t


def check_refused_write(device):
    t = connect(device)
    device.mode = 'refuse'
    select(t, 'SPINDLE_SPEED')
    t.key('\r', '7500', '\r')
    t.wait('✖ Refused')
    t.wait('Refused: the device does not permit')
    # The value of the device stays on the screen.
    t.wait('6000 RPM')
    return t


def check_no_reply(device):
    t = connect(device)
    device.mode = 'silent'
    select(t, 'SPINDLE_SPEED')
    t.key('\r', '7500', '\r')
    t.wait('… Sending', 2)
    t.wait('? Unknown', 9)
    assert 'Confirmed' not in t.screen()
    return t


def check_critical_command(device):
    t = connect(device)
    t.key('4')
    select(t, 'Reset F')
    t.key('\r')
    t.wait('Type the address of the device: 127.0.0.1')
    t.key('\r', '127.0.0', '\r')
    t.wait('The name is not correct')
    assert device.changes() == [], device.changes()
    t.key('.1', '\r')
    # The emulator restarts before it can reply.
    t.wait('Reconnecting' if EMULATOR else '✔ Confirmed')
    assert device.changes() == [(0, 65002, 0)], device.changes()
    return t


def check_command_starts_with_cancel(device):
    t = connect(device)
    t.key('4')
    select(t, 'E_STOP')
    t.key('\r')
    t.wait('Send E_STOP')
    t.key('\r', '\r', '\r')
    time.sleep(.3)
    assert device.changes() == [], device.changes()
    t.key('\r', '\t', '\r')
    t.wait('✔ Confirmed')
    assert device.changes() == [(0, 14, 0)], device.changes()
    return t


def check_read_only(device):
    t = connect(device, '--read-only', control=False)
    t.wait('◇ Read-only')
    t.key('C')
    t.wait('Read-only mode')
    t.key('\x1b')
    time.sleep(.1)
    select(t, 'SPINDLE_SPEED')
    t.key('\r', '7500', '\r', '4', '\r', '\t', '\r')
    time.sleep(.3)
    assert device.changes() == [], device.changes()
    return t


def check_lost_connection(device):
    t = connect(device)
    select(t, 'SPINDLE_SPEED')
    t.key('\r', '7500')
    device.drop(again=False)
    t.wait('Reconnecting')
    t.wait('Writes are blocked')
    screen = t.screen()
    assert re.search(rf'SPINDLE_SPEED_SETPOINT +! +{device.value} RPM', screen), screen
    assert 'New value' not in screen, screen
    t.key('\r', '\r')
    device.back()
    t.wait('● Connected', 20)
    t.wait('◇ Control: nobody')
    t.wait(f' {device.value} RPM')
    assert not re.search('SPINDLE_SPEED_SETPOINT +!', t.screen()), t.screen()
    t.key('\r')
    t.wait('Take Control first')
    assert device.changes() == [], device.changes()
    return t


def check_paste(device):
    t = connect(device)
    text = 'q\r1\r4\r7500\rC\r\x1b[B\r'
    for view in 'D123468':
        t.key(view)
        time.sleep(.1)
        os.write(t.master, f'\x1b[200~{text}\x1b[201~'.encode())
        time.sleep(.15)
        # A terminal that does not mark a paste.
        os.write(t.master, b'\r7500\r')
        time.sleep(.15)
        assert t.app.poll() is None
    assert device.changes() == [], device.changes()
    # An unmarked paste in two reads: the value, and then the line end.
    t.key('1')
    select(t, 'SPINDLE_SPEED')
    t.key('\r')
    t.wait('New value')
    os.write(t.master, b'7500')
    time.sleep(.003)
    os.write(t.master, b'\r')
    t.wait('7500')
    time.sleep(.3)
    assert device.changes() == [], f'the paste wrote a value: {device.changes()}'
    # A person who types Enter later sends the value.
    t.key('\r')
    t.wait('✔ Confirmed')
    assert device.changes() == [(2, 13, 7500)], device.changes()
    return t


def check_end(device):
    """T5 with a recording, for each way to end."""
    for how in ('q', 'ctrl-c', 'SIGTERM', 'SIGINT', 'SIGHUP', 'terminal gone'):
        t = connect(device, control=False)
        clients = getattr(device, 'clients', 0)
        t.key('r' if how == 'q' else 'R')
        t.wait('● Recording')
        time.sleep(1)
        start = time.time()
        if how == 'q':
            t.key('Q')
            t.wait('A recording is in progress')
            t.key('\r')
        elif how == 'ctrl-c':
            t.key('\x03', '\x03')
        elif how == 'terminal gone':
            # The master end closes, as when sshd ends.
            os.close(t.slave)
            os.close(t.master)
        else:
            t.app.send_signal(getattr(signal, how))
        code = t.gone()
        length = time.time() - start
        assert code == (0 if how in ('q', 'ctrl-c') else 1), code
        if how != 'terminal gone':
            t.is_normal()
        samples = t.recording()
        assert samples >= 15, samples
        device.takes_a_client(clients)
        t.close()
        print(f'   {how}: exit code {code}, {length:.2f} s, {samples} samples in the file', flush=True)


def check_stopped_terminal(device):
    """R21 and R9: the terminal does not read; then SIGTERM."""
    t = connect(device, control=False)
    t.key('R')
    t.wait('● Recording')
    t.reading = False
    for n in range(60):
        device.values[4] = n * 1111
        fcntl.ioctl(t.slave, termios.TIOCSWINSZ, struct.pack('HHHH', 30, 100 + n % 2, 0, 0))
        time.sleep(.1)
    # T8: the terminal does not read for 60 s in all.
    before = len(device.packets)
    time.sleep(54)
    reads = (len(device.packets) - before) / 54
    assert reads > 25, f'only {reads} reads/s'
    t.app.send_signal(signal.SIGTERM)
    code = t.gone(5)
    samples, times = t.recording(), {}
    for line in next(Path(t.data.name).glob('dshub/recordings/*.csv')).read_text().splitlines()[1:]:
        ms, space, address = line.split(',')[:3]
        # The backend reads the Control register as a heartbeat each second.
        if (space, address) != ('system', '2'):
            times.setdefault((space, address), []).append(float(ms))
    print(f'   {reads:.1f} reads/s in 54 s, exit code {code}, {samples} samples in the file', flush=True)
    assert samples > 0.9 * reads * 55, 'samples are missing'
    longest = max(b - a for v in times.values() for a, b in zip(v, v[1:]))
    assert longest < 1000, f'a gap of {longest:.0f} ms in the recording'
    print(f'   longest time between two samples {longest:.0f} ms (500 ms wanted)', flush=True)
    t.reading = True
    return t


def check_plot(device):
    """The traces stay in hidden views and after a restart."""
    t = connect(device, control=False)
    for name in ('SPINDLE_SPEED', 'MOTOR_X_ENC'):
        select(t, name)
        t.key('g')
        t.wait('added to Plot 1')
        t.key('\x1b')
        # Esc and a fast key are one sequence of the terminal.
        time.sleep(.3)
    t.key('5')
    t.wait('Plot 1 of 4  60 s  live')
    t.wait('2━')
    time.sleep(1)
    device.clear()
    t.key('8')
    time.sleep(2)
    reads = [p for p in device.packets if p[:2] in ((1, 1), (1, 13))]
    assert 16 <= len(reads) <= 24, f'{len(reads)} reads in 2 s for 2 traces at 5 Hz'
    t.key('5', 'm', '\x1b[C', 'm', 'm', ' ', '+', '-', '\x1b[D')
    t.wait('‖ Paused')
    t.key('\x1b[F')
    t.wait('live')
    saved = Path(t.data.name, 'dshub/tui/settings.json').read_text()
    assert saved.count('SPINDLE_SPEED_SETPOINT') == 1, saved
    assert device.changes() == [], device.changes()
    t.key('q')
    assert t.gone() == 0
    t.is_normal()
    return t


def check_full_disk(device):
    """The recording stops with a message, and the program continues."""
    t = connect(device, control=False, disk='100k')
    t.key('-', '-')
    t.key('R')
    t.wait('● Recording')
    # The warning about the broken Profile file covers the line for some time.
    t.wait('recording-', 20)
    t.wait('Recording stopped after', 40)
    t.wait('No space left')
    assert '● Recording' not in t.screen(), t.screen()
    print('   ' + next(l for l in t.screen().splitlines() if 'stopped' in l), flush=True)
    before = len(device.packets)
    time.sleep(1)
    assert len(device.packets) - before > 50
    t.key('q')
    assert t.gone() == 0
    t.is_normal()
    t.close()
    subprocess.run(['umount', '-l', t.disk], check=True)


DOWN, RIGHT = '\x1b[B', '\x1b[C'


def check_dashboard(device):
    """No Control, then a direct button, a value and a lost connection."""
    t = connect(device, control=False)
    t.key('6')
    t.wait('CNC · Operator  1 of 3')
    # Clear errors, then the stop button below it.
    t.key(DOWN, DOWN, '\r')
    t.wait('Take Control first')
    assert device.changes() == [], device.changes()
    t.key('C')
    t.wait('Take Control of')
    t.key('\r')
    t.wait('Control held')
    device.clear()
    # The other view removes the selection, so Enter does nothing.
    t.key('1', '6', '\r', '\r')
    t.wait('Select a control')
    assert device.changes() == [], device.changes()
    t.key(DOWN, '\r')
    t.wait('Send CLEAR_ERRORS')
    t.key('\r', DOWN, '\r')
    t.wait('[ EMERGENCY STOP ] ✔')
    assert device.changes() == [(0, 14, 0)], device.changes()
    device.clear()
    # The first row of the table in the third dashboard.
    t.key('N', 'N')
    t.wait('CNC · Tuning  3 of 3')
    t.key(DOWN, '\r')
    t.wait('Write MOTOR_X_MAX_VEL')
    t.key('4321', '\r')
    t.wait('the device confirmed the write')
    t.wait('4321')
    assert len(device.changes()) == 1 and '4321' in str(device.changes()), device.changes()
    t.key('N', DOWN, DOWN)
    device.clear()
    device.drop(again=False)
    t.wait('Writes are blocked')
    t.key('\r', '\r')
    device.back()
    t.wait('● Connected', 20)
    t.wait('◇ Control: nobody')
    t.key('\r')
    t.wait('Take Control first')
    assert device.changes() == [], device.changes()
    return t


def check_dashboard_held(device):
    """A held Enter key and a device that does not reply: one packet."""
    t = connect(device)
    t.key('6')
    t.wait('CNC · Operator')
    device.mode = 'silent'
    t.key(DOWN, DOWN)
    for _ in range(40):
        os.write(t.master, b'\r')
        time.sleep(.03)
    os.write(t.master, b'\r' * 40)
    time.sleep(.3)
    assert device.changes() == [(0, 14, 0)], device.changes()
    t.wait('? ', 9)
    # With replies, each packet waits for the reply to the last one.
    device.mode = 'normal'
    device.clear()
    os.write(t.master, b'\r' * 40)
    time.sleep(.5)
    count = len(device.changes())
    assert 1 <= count <= 3, device.changes()
    print(f'   40 Enter keys at one time: {count} packets', flush=True)
    return t


def check_dashboard_refused(device):
    t = connect(device)
    device.mode = 'refuse'
    t.key('6', 'N', 'N')
    t.wait('CNC · Tuning')
    t.key(DOWN, '\r')
    t.wait('Write MOTOR_X_MAX_VEL')
    t.key('4321', '\r')
    t.wait('Refused: the device does not permit')
    t.wait('[ Write ] ✖')
    return t


def check_dashboard_from_file(device):
    """Each button of a Profile from a file asks, and a changed map blocks."""
    def button(label, **more):
        return dict(kind='Button', label=label, value='1', confirm=False, **more)
    moved = dict(space='register', address=13, name='OLD_NAME', data_type='int32_t')
    good = dict(moved, address=14, name='JOG')
    widgets = [button('Harmless', command=14), button('Moved', binding=moved), button('Good', binding=good),
               dict(kind='ValueRead', label='Old value', binding=moved)]
    registers = ''.join(f'int32_t R{i};\n' for i in range(13)) + '/**** read/write *****/\nint32_t NEW_NAME;\nint32_t JOG;\n'
    file = tempfile.NamedTemporaryFile('w', suffix='.dshub-profile')
    json.dump(dict(dshub_profile=1, name='From a file', maps=dict(registers=registers, parameters=''), metadata={}, dashboards=[],
                   nativeDashboards=[dict(id='x', name='File', widgets=widgets)]), file)
    file.flush()
    t = Tui(device.address, '--profile', file.name, profile=False)
    t.wait('Connected')
    t.wait('NEW_NAME')
    t.key('C')
    t.wait('Take Control of')
    t.key('\r')
    t.wait('Control held')
    device.clear()
    t.key('6')
    t.wait('! Needs review: OLD_NAME was at address 13')
    t.key(DOWN, '\r')
    t.wait('(14) to')
    t.key('\r', RIGHT, '\r')
    t.wait('OLD_NAME needs review')
    t.key(RIGHT, '\r')
    t.wait('Write JOG')
    # Cancel, and open again.
    t.key('\r', '\r')
    time.sleep(.2)
    assert device.changes() == [], device.changes()
    t.key('\t', '\r')
    t.wait('the device confirmed the write')
    assert device.changes() == [(2, 14, 1)], device.changes()
    if not EMULATOR:
        time.sleep(1)
        assert not [p for p in device.packets if p[:2] == (1, 13)], 'the changed entry is read'
    return t


def check_release(device):
    """A release needs the dialog and Enter. No write follows it."""
    t = connect(device)
    t.key('C')
    t.wait('Release Control of')
    assert device.changes() == [], device.changes()
    t.key('\r')
    t.wait('Control released')
    t.wait('Control: nobody')
    assert device.changes() == [(5, 0, 0)], device.changes()
    select(t, 'SPINDLE_SPEED')
    t.key('\r')
    t.wait('Take Control first')
    assert device.changes() == [(5, 0, 0)], device.changes()
    return t


def check_address(device):
    """The address box of the Connect view, from the start with no address."""
    host, _, port = device.address.partition(':')
    t = Tui()
    t.wait('Connect to an address')
    t.wait('Space TCP/UDP')
    # Letters are text here. An incorrect address sends nothing.
    t.key(*'10.0.0.300', '\r')
    t.wait('The address is not correct')
    t.key('\x15', *host, '\t', *(port or '22009'), '\r')
    t.wait('● Connected')
    t.wait('JOG_DISTANCE')
    t.wait('Control: nobody')
    t.key('D')
    t.wait('▸')
    t.key('I')
    t.wait('Space TCP/UDP')
    # A connection never takes Control or writes.
    assert device.changes() == [], device.changes()
    t.key('\x1b')
    t.wait('X Disconnect')
    t.key('q')
    assert t.gone() == 0
    return t


def check_views(device):
    """The normal functions with TCP and UDP, and a second client."""
    t = connect(device)
    for view, name in (('2', 'MOTOR_X_MAX_VEL'), ('3', 'DS_PACKET_COUNT'), ('1', 'JOG_DISTANCE')):
        t.key(view)
        t.wait(name)
    select(t, 'JOG')
    t.key('\r', '250', '\r')
    t.wait('✔ Confirmed')
    t.wait('250 counts')
    second = Tui(device.address)
    second.wait('Possibly another client has it', 9)
    second.key('q')
    second.gone()
    second.close()
    assert device.changes() == [(2, 14, 250)], device.changes()
    t.key('q')
    assert t.gone() == 0
    t.is_normal()
    t.close()
    device.clear()
    udp = Tui(device.address, '--udp')
    udp.wait('22011 UDP')
    # The end of the first program released Control.
    udp.key('C')
    udp.wait('Take Control of')
    udp.key('\r')
    udp.wait('Control held')
    udp.key('q')
    assert udp.gone() == 0
    return udp


if __name__ == '__main__':
    ONLY_EMULATOR = ['views']
    # These need a device that refuses, or its internal data.
    ONLY_DEVICE = ['refused_write', 'no_reply', 'stopped_terminal', 'plot', 'full_disk', 'dashboard_held', 'dashboard_refused']
    skip = ONLY_DEVICE if EMULATOR else ONLY_EMULATOR
    names = sys.argv[2:] or [n[6:] for n in globals() if n.startswith('check_') and n[6:] not in skip]
    failed = 0
    for name in names:
        device = Emulator() if EMULATOR else globals().get('device') or Device()
        device.clear()
        if not EMULATOR:
            device.values, device.mode, device.control, device.open = {13: 6000}, 'normal', 0, True
        start = time.time()
        try:
            t = globals()['check_' + name](device)
            if t:
                t.close()
            print(f'PASS {name} ({time.time() - start:.1f} s)', flush=True)
        except (AssertionError, subprocess.TimeoutExpired) as e:
            failed += 1
            print(f'FAIL {name}: {e}', flush=True)
            for app in started:
                if app.poll() is None:
                    app.kill()
                    app.wait()
        device.stop()
        time.sleep(.2)
    sys.exit(1 if failed else 0)
