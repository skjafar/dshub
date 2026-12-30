#!/usr/bin/env python3
"""T10 on this computer: the program in tmux and with the settings of a Linux console.

Usage: tui_terminals.py PROGRAM

It uses the test device and the namespace of tui_check.py, and a private tmux server.
"""
import os, re, subprocess, sys, tempfile, time

import tui_check  # The namespace starts here.

from tui_check import Device, Tui

PROGRAM = os.path.abspath(sys.argv[1])
device = Device()


def colours(raw):
    """The colours of the output. crossterm writes `38;5;N` or `48;5;N`."""
    assert not re.search(r'\x1b\[[0-9;]*[34]8;2;', raw), 'a colour that is not from the 16 colours'
    return {int(n) for n in re.findall(r'[34]8;5;(\d+)', raw)}


def console():
    tui_check.TERM = 'linux'
    t = Tui(device.address)
    t.wait('* Connected')
    for key, text in (('6', 'CNC'), ('8', 'Log'), ('5', 'Plot'), ('7', 'Stream'), ('1', 'JOG_DISTANCE')):
        t.key(key)
        t.wait(text)
        bad = {c for c in t.screen() if c > '\xff'}
        assert not bad, bad
    codes = colours(t.raw.decode(errors='replace'))
    assert max(codes) < 16, codes
    print('   console: only plain characters; colours', *sorted(codes))
    t.key('q')
    assert t.gone() == 0
    t.is_normal()


def tmux():
    with tempfile.TemporaryDirectory() as folder:
        def run(*a):
            return subprocess.run(['tmux', '-S', f'{folder}/tmux', '-f', '/dev/null', *a], capture_output=True, text=True, check=True).stdout
        env = ['-e', f'XDG_DATA_HOME={folder}', '-e', 'LANG=C.UTF-8']
        run('-u', 'new-session', '-d', '-x', '100', '-y', '30', *env, 'sh')
        run('set', '-g', 'status', 'off')
        run('resize-window', '-x', '100', '-y', '30')

        def screen():
            return run('capture-pane', '-p')

        def wait(text):
            end = time.time() + 8
            while text not in screen():
                assert time.time() < end, f'"{text}" did not come:\n{screen()}'
                time.sleep(.05)
        run('send-keys', f'{PROGRAM} {device.address} --profile "CNC Motor Controller"', 'Enter')
        wait('● Connected')
        wait('JOG_DISTANCE')
        lines = screen().splitlines()
        assert lines[2][0] == '╭' and lines[2][-1] == '╮' and len(lines[2]) == 100, lines[2]
        assert all(l[0] in '│╰' and l[-1] in '│╯' for l in lines[3:27] if l.strip()), '\n'.join(lines)
        run('send-keys', '6')
        wait('CNC · Operator')
        run('send-keys', 'F1')
        wait('Esc Close')
        run('send-keys', 'Escape')
        time.sleep(1)
        assert 'Esc Close' not in screen(), 'Esc does not close the help'
        run('resize-window', '-x', '80', '-y', '24')
        wait('6 Dash')
        time.sleep(.5)
        assert max(map(len, screen().splitlines())) == 80, screen()
        run('send-keys', 'q')
        time.sleep(1)
        assert 'Dash' not in screen(), screen()
        run('kill-server')
    print('   tmux: frame, dashboard, F1, Esc, new size and end')


for check in (console, tmux):
    try:
        check()
    finally:
        subprocess.run(['pkill', '-f', f'^tmux -S {tempfile.gettempdir()}/.*/tmux '], check=False)
    print(f'PASS {check.__name__}', flush=True)
os._exit(0)
