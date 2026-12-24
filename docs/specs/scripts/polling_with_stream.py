#!/usr/bin/env python3
"""R21: the polling rate and the frame time of a Plot, with and without a stream.

Usage: polling_with_stream.py DSHUB STREAM_DEVICE SECONDS ROUNDS
(in the DSHub folder; it uses the ports of the emulator, so it needs the rig)

The main window has a Plot of 8 registers at 20 Hz from the emulator. A
daughter window has the Stream pane. Each round runs DSHub one time with no
stream and one time with 16 channels at 48 kHz, in changing sequence. DSHub,
the emulator and the device run in a network namespace that has only the local
interface, so no packet goes to the network.

The layout time has no paint: with two windows, eframe does not tell which
window its frame time belongs to.
"""
import csv, os, statistics, subprocess, sys, tempfile, time
from pathlib import Path

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rn', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

dshub, device, seconds, rounds = sys.argv[1], sys.argv[2], float(sys.argv[3]), int(sys.argv[4])


def quantile(values, q):
    v = sorted(values)
    return v[round((len(v) - 1) * q)] if v else float('nan')


def run(layout, port):
    with tempfile.TemporaryDirectory(prefix='dshub-stream-') as state:
        log, dump = Path(state) / 'frames.csv', Path(state) / 'histories.csv'
        emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        board = subprocess.Popen([device, str(port)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
        time.sleep(.8)
        env = dict(os.environ, XDG_DATA_HOME=state, XDG_CONFIG_HOME=state, DSHUB_SMOKE_SCENE='stream',
                   DSHUB_SMOKE_STREAM=f'{port} 10 dark {layout}', DSHUB_SMOKE_SERIES='0,1,2,3,4,5,6,7',
                   DSHUB_FRAME_LOG=str(log), DSHUB_FRAME_TOTAL='1', DSHUB_HISTORY_DUMP=str(dump))
        app = subprocess.Popen([dshub], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(4 + seconds)
        finally:
            for p in (app, board, emulator):
                p.terminate()
                p.wait(10)
        frames = [r for r in csv.DictReader(log.open()) if r['newest_s']]
        end = float(frames[-1]['t_ms'])
        frames = [r for r in frames if end - float(r['t_ms']) < seconds * 1000]
        samples = {}
        for r in csv.DictReader(dump.open()):
            samples.setdefault(r['address'], []).append(float(r['t']))
    rates, gaps = [], []
    for times in samples.values():
        times = [t for t in times if times[-1] - t < seconds - 1]
        if len(times) > 1:
            rates.append((len(times) - 1) / (times[-1] - times[0]))
            gaps += [(b - a) * 1000 for a, b in zip(times, times[1:])]
    of = lambda window: [float(r['pass_ms']) for r in frames if r['window'] == window]
    main, daughter = of('main'), of('stream-daughter')
    width = next((r['newest_s'] for r in reversed(frames) if r['window'] == 'total'), '?')
    return dict(traces=len(rates), rate=statistics.mean(rates) if rates else float('nan'),
                gap95=quantile(gaps, .95), main=quantile(main, .5), main95=quantile(main, .95),
                fps=len(main) / seconds, daughter=len(daughter) / seconds, width=float(width))


print('layout    | traces | samples/s | gap 95 % ms | main layout ms median / 95 % | main frames/s | daughter frames/s | width')
results = {'poll-only': [], 'poll': []}
for n in range(rounds):
    order = ['poll-only', 'poll'] if n % 2 == 0 else ['poll', 'poll-only']
    for i, layout in enumerate(order):
        r = run(layout, 23200 + 2 * n + i)
        results[layout].append(r)
        print('{:9} | {traces:6} | {rate:9.2f} | {gap95:11.1f} | {main:12.2f} / {main95:12.2f} | {fps:13.1f} | {daughter:17.1f} | {width:.0f}'.format(layout, **r), flush=True)
for key in ('rate', 'gap95', 'main', 'main95'):
    a, b = (statistics.median(r[key] for r in results[k]) for k in ('poll-only', 'poll'))
    print(f'median of rounds, {key:8}: {a:8.2f} -> {b:8.2f} ({(b / a - 1) * 100:+.1f} %)')
