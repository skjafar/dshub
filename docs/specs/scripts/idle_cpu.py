#!/usr/bin/env python3
"""R22: the processor time of DSHub with no stream, against a second build.

Usage: idle_cpu.py DSHUB_A DSHUB_B SECONDS ROUNDS

The two programs run at the same time with empty settings, offline and with no
pointer in the window. The sequence of the starts changes in each round. The
kernel gives the time in ns (schedstat). The programs run in a network
namespace that has only the local interface.
"""
import os, statistics, subprocess, sys, tempfile, time
from pathlib import Path

if os.environ.get('ISOLATED') != '1':
    os.environ['ISOLATED'] = '1'
    os.execvp('unshare', ['unshare', '-rn', 'sh', '-c', 'ip link set lo up && exec "$@"', 'sh',
                          sys.executable, *sys.argv])

programs, seconds, rounds = sys.argv[1:3], float(sys.argv[3]), int(sys.argv[4])


def used(pid):
    return sum(int(p.read_text().split()[0]) for p in Path(f'/proc/{pid}/task').glob('*/schedstat')) / 1e6


results = [[], []]
print('round | A: ms in the time, % | B: ms in the time, %')
for n in range(rounds):
    with tempfile.TemporaryDirectory(prefix='dshub-idle-') as state:
        apps = {}
        for i in ((0, 1) if n % 2 == 0 else (1, 0)):
            home = Path(state) / str(i)
            home.mkdir()
            env = dict(os.environ, XDG_DATA_HOME=str(home), XDG_CONFIG_HOME=str(home))
            apps[i] = subprocess.Popen([programs[i]], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(6)
            start = {i: used(a.pid) for i, a in apps.items()}
            time.sleep(seconds)
            for i, a in apps.items():
                results[i].append(used(a.pid) - start[i])
        finally:
            for a in apps.values():
                a.terminate()
                a.wait(10)
    print(f'{n + 1:5} | ' + ' | '.join(f'{r[-1]:8.1f} ms, {r[-1] / seconds / 10:.3f} %' for r in results), flush=True)
print('median: ' + ', '.join(f'{name} {statistics.median(r) / seconds / 10:.3f} %' for name, r in zip('AB', results)))
