#!/usr/bin/env python3
"""T8: the frame time of the Stream pane with the test device.

Usage: pane_frame_time.py DSHUB STREAM_DEVICE SECONDS SPAN...

DSHUB is a release build with the feature native-smoke. SPAN is a time window
in seconds, or for example 10:hidden for the pane behind another tab. With
10:split-poll the window also polls registers from the emulator, so it needs
the rig. 10:split is the same window with no connection. The script runs DSHub
one time for each window. DSHub and the device run in a network namespace that has only the local interface, so DSHub
sends nothing to the network.

A third part is the place of a still pointer: 10:split:500,300 is over a plot.
DSHub ignores the real pointer in all runs.

WARMUP=600 waits 600 s before the measurement, to fill the store.

The full frame is layout, tessellation and paint, with the GPU.
"""
import csv, os, subprocess, sys, tempfile, time
from pathlib import Path

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rn', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

dshub, device, seconds, *spans = sys.argv[1:]
seconds = float(seconds)


def quantiles(values):
    v = sorted(values)
    at = lambda q: v[round((len(v) - 1) * q)] if v else float('nan')
    return f'{at(.5):6.2f} / {at(.95):6.2f} / {at(1):6.2f}'


def cpu(pid):
    fields = Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')


print('window (s) | frames/s | layout ms: median / 95 % / highest | full frame ms | CPU | memory MB | width')
for n, arg in enumerate(spans):
    span, layout, place = (arg.split(':') + ['', ''])[:3]
    port = 23100 + n
    with tempfile.TemporaryDirectory(prefix='dshub-stream-') as state:
        log = Path(state) / 'frames.csv'
        board = subprocess.Popen([device, str(port)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
        emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                    stdout=subprocess.DEVNULL) if 'poll' in layout else None
        time.sleep(.8 if emulator else 0)
        env = dict(os.environ, XDG_DATA_HOME=state, XDG_CONFIG_HOME=state, DSHUB_SMOKE_SCENE='stream',
                   DSHUB_SMOKE_STREAM=f'{port} {span} dark {layout}', DSHUB_FRAME_LOG=str(log), DSHUB_FRAME_TOTAL='1',
                   DSHUB_SMOKE_POINTER=place.replace(',', ' ') or 'none')
        app = subprocess.Popen([dshub], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(float(os.environ.get('WARMUP', 3)))
            start, used = time.time(), cpu(app.pid)
            time.sleep(seconds)
            load = (cpu(app.pid) - used) / (time.time() - start)
            memory = int(Path(f'/proc/{app.pid}/statm').read_text().split()[1]) * 4096 / 1e6
        finally:
            app.terminate()
            app.wait(10)
            board.kill()
            if emulator:
                emulator.terminate()
                emulator.wait(10)
            board.wait()
        rows = [r for r in csv.DictReader(log.open()) if r['newest_s'] and float(r['t_ms']) > start * 1000]
    main = [float(r['pass_ms']) for r in rows if r['window'] == 'main']
    total = [r for r in rows if r['window'] == 'total']
    width = total[-1]['newest_s'] if total else '?'
    print(f'{arg:>10} | {len(main) / seconds:8.1f} | {quantiles(main)} | '
          f'{quantiles([float(r["pass_ms"]) for r in total])} | {load * 100:.0f} % | {memory:.0f} | {width}', flush=True)
