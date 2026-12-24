#!/usr/bin/env python3
"""T7: DSHub draws and records 16 channels at 48 kHz.

Usage: record_load.py DSHUB STREAM_DEVICE SECONDS record|record-csv FOLDER

FOLDER is on a real disk with enough space (3.2 MB/s raw, about 10 MB/s CSV).
The script checks the file with its own reader, and then deletes it. DSHub and
the device run in a network namespace that has only the local interface.
"""
import os, shutil, subprocess, sys, tempfile, time
from pathlib import Path

from check_raw import check_raw

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rn', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

dshub, device, seconds, layout, folder = sys.argv[1], sys.argv[2], float(sys.argv[3]), sys.argv[4], sys.argv[5]
port = 23700


def check_csv(path):
    rows = gaps = 0
    index = None
    with path.open() as f:
        columns = next(f).count(',')
        for line in f:
            if line.count(',') != columns or not line.endswith('\n'):
                break
            now = int(line[:line.index(',')])
            if index is not None:
                gaps += now - index
            index = now + 1
            rows += 1
    return '-', rows, '-', gaps


state = Path(tempfile.mkdtemp(prefix='dshub-record-', dir=folder))
try:
    board = subprocess.Popen([device, str(port)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
    time.sleep(.5)
    env = dict(os.environ, XDG_DATA_HOME=str(state), XDG_CONFIG_HOME=str(state), DSHUB_SMOKE_SCENE='stream',
               DSHUB_SMOKE_STREAM=f'{port} 10 dark {layout}')
    app = subprocess.Popen([dshub], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        ticks = os.sysconf('SC_CLK_TCK')
        start = time.time()
        step = max(seconds / 10, 5)
        print('time s | memory MB | file MB')
        used = 0
        while time.time() - start < seconds:
            time.sleep(min(step, max(.1, seconds - (time.time() - start))))
            status = Path(f'/proc/{app.pid}/status').read_text()
            memory = next(int(l.split()[1]) for l in status.split('\n') if l.startswith('VmRSS'))
            size = sum(f.stat().st_size for f in state.rglob('stream-*'))
            stat = Path(f'/proc/{app.pid}/stat').read_text().rsplit(')', 1)[1].split()
            used = (int(stat[11]) + int(stat[12])) / ticks
            print(f'{time.time() - start:6.0f} | {memory / 1024:9.0f} | {size / 1e6:7.0f}', flush=True)
        print(f'CPU {used / (time.time() - start) * 100:.0f} %')
    finally:
        for p in (app, board):
            p.terminate()
            p.wait(10)
    for f in state.rglob('stream-*'):
        packets, frames, lost, gaps = (check_raw if f.suffix == '.dsraw' else check_csv)(f)
        print(f'{f.name}: {packets} packets, {frames} frames ({frames / 48000:.1f} s), '
              f'lost {lost} packets, missing {gaps} frames, {f.stat().st_size / max(frames, 1):.0f} bytes per frame')
finally:
    shutil.rmtree(state)
