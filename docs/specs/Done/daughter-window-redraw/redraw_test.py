#!/usr/bin/env python3
"""Tests T1, T2, T3, T5 and T8 of the daughter-window-redraw spec.

Usage (from the repository root, Hyprland only, with the rig):
  cargo build --locked --release --features native-smoke --target-dir target/native-smoke-build
  python3 docs/specs/Done/daughter-window-redraw/redraw_test.py TEST [--x11] [--label NAME]

TEST:
  t1    Hide the main window for 10 s. The daughter must continue to draw.
  t2    Hide the daughter window for 10 s. The main window must continue to draw.
  t3    Hide the main window for 150 s. Then compare the Plot history with the
        sample rate, and record the memory of the process.
  close Hide the main window, then close the daughter (DSHUB_SMOKE_CLOSE_FILE).
        The daughter window must be gone in 2 s, with the main window hidden.
  t5    Performance: 60 s idle (no emulator), then 60 s live with two daughters.
--x11   Start DSHub with WAYLAND_DISPLAY not set (XWayland), for T8.
--proto c1|c3  Only for the P1 prototype builds (DSHUB_PROTO). The final build has no switch.
--binary PATH  Use another build of DSHub.
--live-only    T5 with no idle phase.

The script moves only the windows of the DSHub process that it starts. It moves
a window to a workspace that no monitor shows, and then back.
The results go to logs/<label>/ in this folder.
"""
import argparse
import hashlib
import json
import os
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
# The repository root: the first folder above this one with a Cargo.toml.
ROOT = next(p for p in HERE.parents if (p / 'Cargo.toml').exists())
BINARY = ROOT / 'target/native-smoke-build/release/dshub'
SAMPLE_S = 0.05  # The Plot poll period of the redraw scene.
HIDDEN_WORKSPACE = 97


def hypr(*args):
    return subprocess.run(['hyprctl', *args], capture_output=True, text=True, check=True).stdout


def clients(pid):
    return [c for c in json.loads(hypr('clients', '-j')) if c['pid'] == pid]


def wait_windows(pid, count, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        found = [c for c in clients(pid) if c['title'].startswith('DSHub')]
        if len(found) >= count:
            return found
        time.sleep(.3)
    raise SystemExit(f'DSHub did not show {count} windows in {timeout} s')


def shown_workspaces():
    return {m['activeWorkspace']['id'] for m in json.loads(hypr('monitors', '-j'))}


def layout():
    return {c['address']: c['workspace']['id'] for c in json.loads(hypr('clients', '-j'))}


def move(window, workspace):
    """Moves one window (Hyprland 0.57 Lua dispatch) and checks that no other window moved."""
    before = layout()
    hypr('dispatch', f'hl.dsp.window.move({{ workspace = {workspace}, follow = false, '
                     f'window = "address:{window["address"]}" }})')
    time.sleep(.3)
    after = layout()
    changed = {a for a in before if a in after and before[a] != after[a]}
    if changed != {window['address']} or after[window['address']] != workspace:
        raise SystemExit(f'Unexpected move: changed {changed}, expected only {window["address"]} '
                         f'to workspace {workspace}. Stopped.')


def screenshot(window, path):
    if not shutil.which('grim'):
        return None
    x, y = window['at']
    w, h = window['size']
    # grim can wait for a compositor permission dialog: do not block the test.
    try:
        subprocess.run(['grim', '-g', f'{x},{y} {w}x{h}', str(path)], check=True, timeout=3)
    except (subprocess.TimeoutExpired, subprocess.CalledProcessError):
        return None
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Probe:
    """Samples the CPU time and the memory of a process each second."""

    def __init__(self, pid, path):
        self.pid, self.rows = pid, []
        self.path = path
        self.ticks = os.sysconf('SC_CLK_TCK')

    def sample(self):
        stat = Path(f'/proc/{self.pid}/stat').read_text().rsplit(')', 1)[1].split()
        cpu = (int(stat[11]) + int(stat[12])) / self.ticks
        rss = next(int(l.split()[1]) for l in Path(f'/proc/{self.pid}/status').read_text().splitlines()
                   if l.startswith('VmRSS'))
        self.rows.append((time.time(), cpu, rss))

    def run_for(self, seconds, marks=()):
        """Samples for `seconds`; `marks` is a list of (offset, function)."""
        start = time.time()
        marks = sorted(marks, key=lambda m: m[0])
        while time.time() - start < seconds:
            while marks and time.time() - start >= marks[0][0]:
                marks.pop(0)[1]()
            self.sample()
            time.sleep(1)
        for _, function in marks:
            function()

    def save(self):
        with open(self.path, 'w') as f:
            f.write('t,cpu_s,rss_kb\n')
            for t, cpu, rss in self.rows:
                f.write(f'{t:.3f},{cpu:.2f},{rss}\n')

    def between(self, t0, t1):
        rows = [r for r in self.rows if t0 <= r[0] <= t1]
        if len(rows) < 2:
            return None
        cpu = (rows[-1][1] - rows[0][1]) / (rows[-1][0] - rows[0][0]) * 100
        return {'cpu_percent': round(cpu, 1), 'rss_kb_first': rows[0][2], 'rss_kb_last': rows[-1][2],
                'rss_kb_max': max(r[2] for r in rows)}


def read_frames(path):
    frames = []
    for line in Path(path).read_text().splitlines()[1:]:
        t, window, ms, drained, newest = line.split(',')
        frames.append((float(t) / 1000, window, float(ms), int(drained), float(newest)))
    return frames


def phase(frames, t0, t1):
    out = {}
    for window in sorted({f[1] for f in frames}):
        rows = [f for f in frames if f[1] == window and t0 <= f[0] < t1]
        if not rows:
            out[window] = {'frames': 0, 'fps': 0.0}
            continue
        ms = sorted(r[2] for r in rows)
        out[window] = {
            'frames': len(rows),
            'fps': round(len(rows) / (t1 - t0), 1),
            'pass_ms_median': round(statistics.median(ms), 2),
            'pass_ms_p95': round(ms[min(len(ms) - 1, int(len(ms) * .95))], 2),
            'newest_sample_advance_s': round(rows[-1][4] - rows[0][4], 2),
            'max_drained': max(r[3] for r in rows),
        }
    return out


def gaps(dump, t0, t1):
    """Gaps in the Plot histories between t0 and t1 (wall-clock s)."""
    series = {}
    for line in Path(dump).read_text().splitlines()[1:]:
        space, address, t, _ = line.split(',')
        series.setdefault(f'{space}:{address}', []).append(float(t))
    out = {}
    for key, ts in sorted(series.items()):
        ts = sorted(t for t in ts if t0 - 5 <= t <= t1 + 5)
        worst = max((b - a for a, b in zip(ts, ts[1:])), default=None)
        out[key] = {'samples': len(ts), 'largest_gap_s': None if worst is None else round(worst, 3),
                    'gaps_over_0.5s': sum(1 for a, b in zip(ts, ts[1:]) if b - a > .5),
                    'expected_samples': round((t1 - t0 + 10) / SAMPLE_S)}
    return out


def start_emulator():
    emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                cwd=ROOT, stdout=subprocess.DEVNULL)
    time.sleep(.8)
    return emulator


def start_dshub(out, state, daughters, x11, proto='', extra=None):
    env = os.environ.copy()
    env.update(extra or {})
    env.update(DSHUB_SMOKE_SCENE='redraw', DSHUB_SMOKE_SERIES='0,1,2,3,4,5,6,7',
               DSHUB_SMOKE_DAUGHTERS=str(daughters), XDG_DATA_HOME=state, XDG_CONFIG_HOME=state,
               DSHUB_FRAME_LOG=str(out / 'frames.csv'), DSHUB_HISTORY_DUMP=str(out / 'history.csv'))
    if x11:
        env.pop('WAYLAND_DISPLAY', None)
    if proto:
        env['DSHUB_PROTO'] = proto
    log = open(out / 'dshub.log', 'w')
    return subprocess.Popen([str(ARGS.binary or BINARY)], cwd=ROOT, env=env, stdout=log, stderr=log)


def hide_test(args, out, hidden_s, hide_main):
    assert HIDDEN_WORKSPACE not in shown_workspaces()
    result = {}
    with tempfile.TemporaryDirectory(prefix='dshub-redraw-') as state:
        emulator = start_emulator()
        app = start_dshub(out, state, 1, args.x11, args.proto)
        try:
            windows = wait_windows(app.pid, 2)
            main = next(w for w in windows if w['title'].startswith('DSHub —'))
            daughter = next(w for w in windows if w['title'].startswith('DSHub ·'))
            target, other = (main, daughter) if hide_main else (daughter, main)
            home = target['workspace']['id']
            probe = Probe(app.pid, out / 'process.csv')
            probe.run_for(10)  # Warm-up: the histories fill.
            t_before = time.time()
            probe.run_for(10)
            t_hide = time.time()
            move(target, HIDDEN_WORKSPACE)
            shots = {}
            shot_window = [w for w in clients(app.pid) if w['address'] == other['address']][0]
            probe.run_for(hidden_s, [
                (2, lambda: shots.setdefault('a', screenshot(shot_window, out / 'shown-a.png'))),
                (7, lambda: shots.setdefault('b', screenshot(shot_window, out / 'shown-b.png'))),
            ])
            t_show = time.time()
            move(target, home)
            probe.run_for(10)
            t_end = time.time()
        finally:
            app.send_signal(signal.SIGTERM)
            app.wait(timeout=10)
            emulator.terminate()
            emulator.wait(timeout=5)
    probe.save()
    frames = read_frames(out / 'frames.csv')
    result['hidden_window'] = 'main' if hide_main else 'daughter'
    result['hidden_s'] = round(t_show - t_hide, 1)
    result['before'] = phase(frames, t_before, t_hide)
    result['hidden'] = phase(frames, t_hide + .5, t_show)
    result['after'] = phase(frames, t_show, t_end)
    result['process_before'] = probe.between(t_before, t_hide)
    result['process_hidden'] = probe.between(t_hide, t_show)
    result['process_after'] = probe.between(t_show, t_end)
    if shots.get('a') and shots.get('b'):
        result['screenshots_same'] = shots['a'] == shots['b']
    result['history'] = gaps(out / 'history.csv', t_hide, t_show)
    return result


def close_test(args, out):
    assert HIDDEN_WORKSPACE not in shown_workspaces()
    result = {}
    with tempfile.TemporaryDirectory(prefix='dshub-redraw-') as state:
        signal_file = Path(state) / 'close-daughter'
        emulator = start_emulator()
        app = start_dshub(out, state, 1, args.x11, args.proto,
                          {'DSHUB_SMOKE_CLOSE_FILE': str(signal_file)})
        try:
            windows = wait_windows(app.pid, 2)
            main = next(w for w in windows if w['title'].startswith('DSHub —'))
            daughter = next(w for w in windows if w['title'].startswith('DSHub ·'))
            home = main['workspace']['id']
            time.sleep(5)
            move(main, HIDDEN_WORKSPACE)
            time.sleep(3)
            signal_file.touch()
            t_close = time.time()
            gone_s = None
            while time.time() - t_close < 10:
                if not any(c['address'] == daughter['address'] for c in clients(app.pid)):
                    gone_s = round(time.time() - t_close, 2)
                    break
                time.sleep(.1)
            result['signal_taken'] = not signal_file.exists()
            result['daughter_gone_s'] = gone_s
            result['main_hidden_at_close'] = True
            move(main, home)
            time.sleep(2)
            left = [c for c in clients(app.pid) if c['title'].startswith('DSHub')]
            result['windows_after_show'] = len(left)
        finally:
            app.send_signal(signal.SIGTERM)
            app.wait(timeout=10)
            emulator.terminate()
            emulator.wait(timeout=5)
    result['pass'] = gone_s is not None and gone_s <= 2 and result['windows_after_show'] == 1
    return result


def sizes(pid):
    return {w['title'].split(' ')[1] + str(i): w['size']
            for i, w in enumerate(clients(pid)) if w['title'].startswith('DSHub')}


def performance(args, out):
    result = {}
    if not args.live_only:
        with tempfile.TemporaryDirectory(prefix='dshub-redraw-') as state:
            # Idle: no emulator, so the connection fails and nothing is live.
            app = start_dshub(out, state, 2, args.x11, args.proto)
            try:
                wait_windows(app.pid, 3)
                probe = Probe(app.pid, out / 'process-idle.csv')
                probe.run_for(10)
                t0 = time.time()
                probe.run_for(60)
                t1 = time.time()
            finally:
                app.send_signal(signal.SIGTERM)
                app.wait(timeout=10)
            probe.save()
            result['idle'] = {'process': probe.between(t0, t1),
                              'windows': phase(read_frames(out / 'frames.csv'), t0, t1)}
    with tempfile.TemporaryDirectory(prefix='dshub-redraw-') as state:
        emulator = start_emulator()
        app = start_dshub(out, state, 2, args.x11, args.proto)
        try:
            wait_windows(app.pid, 3)
            probe = Probe(app.pid, out / 'process-live.csv')
            probe.run_for(10)
            result['window_sizes'] = sizes(app.pid)
            t0 = time.time()
            probe.run_for(60)
            t1 = time.time()
        finally:
            app.send_signal(signal.SIGTERM)
            app.wait(timeout=10)
            emulator.terminate()
            emulator.wait(timeout=5)
        probe.save()
        result['live'] = {'process': probe.between(t0, t1), 'windows': phase(read_frames(out / 'frames.csv'), t0, t1)}
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('test', choices=['t1', 't2', 't3', 't5', 'close'])
    parser.add_argument('--x11', action='store_true')
    parser.add_argument('--label', default='')
    parser.add_argument('--proto', default='', choices=['', 'c1', 'c3'],
                        help='The P1 prototype (DSHUB_PROTO); empty for the base')
    parser.add_argument('--binary', default='')
    parser.add_argument('--live-only', action='store_true')
    args = parser.parse_args()
    global ARGS
    ARGS = args
    if not BINARY.exists():
        raise SystemExit(f'Build {BINARY} first (see the usage).')
    name = args.label or ((args.proto or 'base') + '-' + args.test + ('-x11' if args.x11 else ''))
    out = HERE / 'logs' / name
    out.mkdir(parents=True, exist_ok=True)
    if args.test == 't1':
        result = hide_test(args, out, 10, True)
    elif args.test == 't2':
        result = hide_test(args, out, 10, False)
    elif args.test == 't3':
        # 150 s: more than the 20,000-event queue holds at 160 events each second.
        result = hide_test(args, out, 150, True)
    elif args.test == 'close':
        result = close_test(args, out)
    else:
        result = performance(args, out)
    result['x11'] = args.x11
    result['proto'] = args.proto or 'base'
    (out / 'result.json').write_text(json.dumps(result, indent=1))
    print(json.dumps(result, indent=1))


if __name__ == '__main__':
    main()
