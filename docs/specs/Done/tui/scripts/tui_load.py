#!/usr/bin/env python3
"""T6: the resources of a program with the emulator (it needs the rig).

Usage: tui_load.py tui|gui LABEL SECONDS WARMUP COMMAND...

"tui" starts the command in a pseudo-terminal of 120 x 40 and acts as the
terminal: it reads all output and answers status requests. "gui" starts a
program with a window: do not cover it. The emulator and the program run in a
network namespace that has only the local interface, so no packet goes to the
network. Variables of the environment go to the program. For dshub-tui, SPAN=60
gives it the task of tui_task.py with this time in s, and KEYS has the keys to
type after 3 s.

The kernel gives the processor time in ns (schedstat). Anonymous memory is the
part of RSS that is not a file. The last part of the line is the load of the
computer (1 minute) and its available memory.
"""
import fcntl, os, pty, re, struct, subprocess, sys, tempfile, termios, threading, time
from pathlib import Path
from tui_task import settings

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rn', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

kind, label, seconds, warmup, command = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4]), sys.argv[5:]


def used(pid):
    """The processor time in s of all threads with the same name."""
    times = {}
    for task in Path(f'/proc/{pid}/task').iterdir():
        name = (task / 'comm').read_text().strip()
        times[name] = times.get(name, 0) + int((task / 'schedstat').read_text().split()[0]) / 1e9
    return times


def memory(pid):
    text = Path(f'/proc/{pid}/status').read_text()
    return [int(re.search(rf'{key}:\s+(\d+)', text)[1]) * 1024 / 1e6 for key in ('VmRSS', 'RssAnon')]


output = [0, 0]  # bytes, status requests (one for each frame)


def terminal(fd):
    tail = b''
    while True:
        try:
            data = os.read(fd, 65536)
        except OSError:
            return
        if not data:
            return
        output[0] += len(data)
        n = (tail + data).count(b'\x1b[5n')
        tail = data[-3:]
        output[1] += n
        if n:
            os.write(fd, b'\x1b[0n' * n)


with tempfile.TemporaryDirectory(prefix='dshub-tui-') as state:
    emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(.8)
    motion = subprocess.Popen([sys.executable, Path(__file__).with_name('cnc_motion.py')])
    if 'SPAN' in os.environ:
        settings(state, float(os.environ['SPAN']))
    env = dict(os.environ, XDG_DATA_HOME=state, XDG_CONFIG_HOME=state)
    master = None
    if kind == 'tui':
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 40, 120, 0, 0))
        app = subprocess.Popen(command, env=dict(env, TERM='xterm-256color'), stdin=slave, stdout=slave,
                               stderr=slave, start_new_session=True,
                               preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        os.close(slave)
        threading.Thread(target=terminal, args=(master,), daemon=True).start()
    else:
        app = subprocess.Popen(command, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        time.sleep(3)
        for key in os.environ.get('KEYS', ''):
            os.write(master, key.encode())
            time.sleep(.2)
        time.sleep(warmup)
        start, cpu, sent = time.time(), used(app.pid), list(output)
        time.sleep(seconds)
        length = time.time() - start
        threads = {name: (t - cpu.get(name, 0)) / length * 100 for name, t in used(app.pid).items()}
        cpu = sum(threads.values())
        rate, frames = [(b - a) / length for a, b in zip(sent, output)]
        rss, anonymous = memory(app.pid)
        assert app.poll() is None, 'the program ended'
        assert motion.poll() is None, 'the motion ended'
    finally:
        for p in (app, motion, emulator):
            p.terminate()
        for p in (app, motion, emulator):
            p.wait(10)
load = os.getloadavg()[0]
free = int(re.search(r'MemAvailable:\s+(\d+)', Path('/proc/meminfo').read_text())[1]) / 1024
most = ', '.join(f'{name} {t:.2f}' for name, t in sorted(threads.items(), key=lambda x: -x[1])[:4])
print(f'{label}: {cpu:.3f} % of one core ({most}), RSS {rss:.1f} MB, anonymous {anonymous:.1f} MB'
      + (f', {rate / 1000:.2f} KB/s, {frames:.1f} frames/s' if master else '')
      + f' | computer: load {load:.2f}, {free:.0f} MB available', flush=True)
