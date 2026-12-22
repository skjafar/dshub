#!/usr/bin/env python3
"""T6 steps 7 and 16 of the daughter-window-redraw spec. No window moves.

Usage (from the repository root, Hyprland only, with the rig and a running emulator):
  python3 docs/specs/Done/daughter-window-redraw/persist_test.py [--binary PATH]

Step 7:  run the redraw scene with one daughter for 15 s, then stop DSHub.
         The size of the daughter in app.ron must be the size that Hyprland shows.
Step 16: start DSHub again from the same settings, with no smoke scene and no
         connection. The daughter opens again. In 40 s of idle time, app.ron
         must not change.
The result goes to logs/persist/result.json in this folder.
"""
import argparse
import json
import os
import re
import signal
import subprocess
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = next(p for p in HERE.parents if (p / 'Cargo.toml').exists())
BINARY = ROOT / 'target/native-smoke-build/release/dshub'


def dshub_windows(pid):
    out = subprocess.run(['hyprctl', 'clients', '-j'], capture_output=True, text=True, check=True).stdout
    return [c for c in json.loads(out) if c['pid'] == pid and c['title'].startswith('DSHub')]


def wait_windows(pid, count, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        found = dshub_windows(pid)
        if len(found) >= count:
            return found
        time.sleep(.3)
    raise SystemExit(f'DSHub did not show {count} windows in {timeout} s')


def stop(app):
    app.send_signal(signal.SIGTERM)
    app.wait(timeout=10)


def saved_windows(ron):
    """The `size` values of the saved daughter windows in app.ron."""
    text = ron.read_text()
    return [[float(a), float(b)] for a, b in re.findall(r'\\"size\\":\[([0-9.]+),([0-9.]+)\]', text)]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--binary', default=str(BINARY))
    args = parser.parse_args()
    out = HERE / 'logs' / 'persist'
    out.mkdir(parents=True, exist_ok=True)
    result = {}
    with tempfile.TemporaryDirectory(prefix='dshub-persist-') as state:
        env = os.environ.copy()
        env.update(XDG_DATA_HOME=state, XDG_CONFIG_HOME=state)
        ron = Path(state) / 'dshub' / 'app.ron'
        log = open(out / 'dshub.log', 'w')
        # Step 7.
        scene = dict(env, DSHUB_SMOKE_SCENE='redraw', DSHUB_SMOKE_SERIES='0,1', DSHUB_SMOKE_DAUGHTERS='1')
        app = subprocess.Popen([args.binary], cwd=ROOT, env=scene, stdout=log, stderr=log)
        try:
            wait_windows(app.pid, 2)
            time.sleep(15)
            shown = [w['size'] for w in dshub_windows(app.pid) if w['title'].startswith('DSHub ·')]
        finally:
            stop(app)
        candidates = sorted(Path(state).rglob('app.ron'))
        ron = candidates[0] if candidates else ron
        if ron.exists():
            (out / 'app-step7.ron').write_text(ron.read_text())
        result['step7_shown_size'] = shown
        result['step7_saved_sizes'] = saved_windows(ron) if ron.exists() else None
        result['step7_pass'] = bool(shown) and result['step7_saved_sizes'] is not None and any(
            abs(s[0] - shown[0][0]) <= 2 and abs(s[1] - shown[0][1]) <= 2 for s in result['step7_saved_sizes'])
        # Step 16.
        app = subprocess.Popen([args.binary], cwd=ROOT, env=env, stdout=log, stderr=log)
        try:
            windows = wait_windows(app.pid, 2)
            result['step16_windows'] = len(windows)
            time.sleep(10)  # The first autosave after the start.
            before = ron.stat().st_mtime
            time.sleep(40)
            after = ron.stat().st_mtime
        finally:
            stop(app)
        result['step16_mtime_change_s'] = round(after - before, 3)
        result['step16_pass'] = after == before
    (out / 'result.json').write_text(json.dumps(result, indent=1))
    print(json.dumps(result, indent=1))


if __name__ == '__main__':
    main()
