#!/usr/bin/env python3
"""The Stream pane in a daughter window, with the main window hidden.

Usage: hidden_window.py DSHUB STREAM_DEVICE [HIDDEN_SECONDS] (default 60)

Hyprland only. The emulator uses its usual ports, so the test needs the rig.
ASK THE USER FIRST: the main window of DSHub goes to a workspace that no
monitor shows, and then comes back. The script moves only this window, and it
stops if a different window moves.

DSHub, the emulator and the device run in a network namespace that has only
the local interface. DSHub records the stream, and an independent reader looks
for missing frames. The time window of the pane is 100 s, so the picture at the
end shows the hidden time. The picture goes to target/hidden-window/.
"""
import csv, json, os, subprocess, sys, tempfile, time
from pathlib import Path

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rn', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / 'Done/daughter-window-redraw')]
import redraw_test
from check_raw import check_raw
from redraw_test import HIDDEN_WORKSPACE, clients, move, screenshot, shown_workspaces, wait_windows

# A window on a special workspace has no workspace number in Hyprland 0.57.
redraw_test.layout = lambda: {c['address']: c['workspace'].get('id', c['workspace']['name'])
                              for c in json.loads(redraw_test.hypr('clients', '-j'))}

dshub, device = sys.argv[1], sys.argv[2]
hidden = float(sys.argv[3]) if len(sys.argv) > 3 else 60
assert HIDDEN_WORKSPACE not in shown_workspaces()
OUT = HERE.parents[2] / 'target/hidden-window'
OUT.mkdir(parents=True, exist_ok=True)

with tempfile.TemporaryDirectory(prefix='dshub-hidden-', dir=HERE.parents[2] / 'target') as state:
    log = Path(state) / 'frames.csv'
    emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                cwd=HERE.parents[2], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    board = subprocess.Popen([device, '23800'], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
    time.sleep(.8)
    env = dict(os.environ, XDG_DATA_HOME=state, XDG_CONFIG_HOME=state, DSHUB_SMOKE_SCENE='stream',
               DSHUB_SMOKE_STREAM='23800 100 dark poll-record', DSHUB_FRAME_LOG=str(log))
    app = subprocess.Popen([dshub], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        windows = wait_windows(app.pid, 2)
        main = next(w for w in windows if w['title'].startswith('DSHub —'))
        home = main['workspace']['id']
        time.sleep(12)
        marks = [time.time()]
        move(main, HIDDEN_WORKSPACE)
        time.sleep(hidden)
        marks.append(time.time())
        move(main, home)
        time.sleep(10)
        marks.append(time.time())
        daughter = next(w for w in clients(app.pid) if w['title'].startswith('DSHub ·'))
        shot = screenshot(daughter, OUT / 'stream-daughter.png')
    finally:
        for p in (app, board, emulator):
            p.terminate()
            p.wait(10)
    frames = [(float(r['t_ms']) / 1000, r['window']) for r in csv.DictReader(log.open())]
    spans = {'before': (marks[0] - 10, marks[0]), 'hidden': (marks[0] + .5, marks[1]), 'after': (marks[1] + .5, marks[2])}
    print('phase  | seconds | main frames/s | Stream frames/s | longest time between Stream frames, ms')
    for name, (a, b) in spans.items():
        main_t = [t for t, w in frames if w == 'main' and a <= t < b]
        stream = [t for t, w in frames if w == 'stream-daughter' and a <= t < b]
        longest = max((y - x for x, y in zip(stream, stream[1:])), default=float('nan'))
        print(f'{name:6} | {b - a:7.1f} | {len(main_t) / (b - a):13.1f} | {len(stream) / (b - a):15.1f} | {longest * 1000:.0f}')
    for f in Path(state).rglob('stream-*.dsraw'):
        packets, count, lost, missing = check_raw(f)
        print(f'{packets} packets, {count} frames ({count / 48000:.1f} s), lost {lost} packets, missing {missing} frames')
    print('picture:', OUT / 'stream-daughter.png' if shot else 'none (grim gave no picture)')
