#!/usr/bin/env python3
"""T7: the reaction of a key over a slow SSH connection (it needs the rig).

Usage: tui_ssh.py LABEL SECONDS ROUND_TRIP_MS KBIT VIEW [OPTIONS of dshub-tui]

VIEW gives the task and the keys:
  table  Registers at 2 Hz. Arrow keys select a row; the Inspector must change.
  fast   The same at 10 Hz, so that many values change in each picture.
  plot   Plot of 60 s with 8 traces. E opens and Enter closes a dialog.
  dash   The three CNC dashboards. N shows the next one, so all cards change.
  stream The Stream view with 16 channels at 48 kHz and a raw recording. X
         opens and Enter closes a dialog. Needs examples/stream_device.
  echo   The control: `cat` returns each key. It shows the delay of the
         connection and of a busy computer, without dshub-tui.
PROGRAM in the environment is another dshub-tui, to compare two of them.
The tasks of dshub-tui also read the 30 values of the plots at 5 Hz and record.

The reaction has two times: the first new text, and the complete change. The keys and the
pictures use the same connection, so a queue of old pictures delays the keys.

At the end, the script stops the SSH client. The remote program must complete
its recording and end (T5).

The script starts its own sshd as the present user, with temporary keys, on
port 2222 of a network namespace that has only the local interface. No other
computer can reach it. The delay and the limit apply only to the SSH port, not
to the emulator.
"""
import fcntl, os, pty, random, re, select, statistics, struct, subprocess, sys, tempfile, termios, time
from pathlib import Path
from tui_screen import Screen
from tui_task import settings

uid, gid = os.getuid(), os.getgid()
if os.environ.get('ISOLATED') != '1':
    delay, limit = float(sys.argv[3]) / 2, sys.argv[4]
    os.environ['ISOLATED'] = '1'
    # Small packets, as on a real network. Each direction has its own limit.
    setup = (f'ip link set lo up mtu 1500 gso_max_segs 1 && tc qdisc add dev lo root handle 1: prio bands 5 && '
             + ' && '.join(f'tc qdisc add dev lo parent 1:{n} handle {n}0: netem delay {delay}ms rate {limit}kbit && '
                           f'tc filter add dev lo parent 1: protocol ip u32 match ip protocol 6 0xff '
                           f'match ip {side} 2222 0xffff flowid 1:{n}' for n, side in ((4, 'sport'), (5, 'dport')))
             # sshd wants to give the terminal to the group tty, which the namespace does not have.
             + ' && grep -v ^tty: /etc/group > "$GROUPS_FILE" && mount --bind "$GROUPS_FILE" /etc/group && rm "$GROUPS_FILE"'
             + f' && exec unshare -U --map-user={uid} --map-group={gid} "$@"')
    os.environ['GROUPS_FILE'] = tempfile.mkstemp(prefix='dshub-group-')[1]
    os.execvp('unshare', ['unshare', '-rnm', 'sh', '-c', setup, 'sh', sys.executable, *sys.argv])

label, seconds, view, options = sys.argv[1], float(sys.argv[2]), sys.argv[5], ' '.join(sys.argv[6:])
quantile = lambda v, q: sorted(v)[round((len(v) - 1) * q)] if v else float('nan')

with tempfile.TemporaryDirectory(prefix='dshub-ssh-') as folder:
    f = Path(folder)
    settings(f, 60, 100 if view == 'fast' else 500)
    command = (f'XDG_DATA_HOME={f} {os.environ.get("PROGRAM", "target/release/dshub-tui")} 127.0.0.1 --profile "CNC Motor Controller" {options}')
    for name in ('host', 'user'):
        subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', f / name], check=True)
    (f / 'config').write_text(f'''Port 2222
ListenAddress 127.0.0.1
HostKey {f}/host
AuthorizedKeysFile {f}/user.pub
PidFile none
StrictModes no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
''')
    if view == 'echo':
        command = 'stty -icanon -echo; cat'
    emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(.8)
    motion = subprocess.Popen([sys.executable, Path(__file__).with_name('cnc_motion.py')])
    server = subprocess.Popen(['/usr/bin/sshd', '-D', '-e', '-f', f / 'config'], stderr=(f / 'log').open('w'))
    if view == 'stream':
        board = subprocess.Popen(['target/release/examples/stream_device', '23700'], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
    time.sleep(1)
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 40, 120, 0, 0))
    client = subprocess.Popen(
        ['ssh', '-tt', '-F', 'none', '-p', '2222', '-i', f / 'user', '-o', 'IdentitiesOnly=yes', '-o', 'IdentityAgent=none',
         '-o', f'UserKnownHostsFile={f}/known', '-o', 'StrictHostKeyChecking=accept-new', '127.0.0.1',
         f'cd {os.getcwd()} && {command}'],
        env=dict(os.environ, TERM='xterm-256color'), stdin=slave, stdout=slave, stderr=slave, start_new_session=True,
        preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
    os.close(slave)
    screen = Screen(120, 40, lambda data: os.write(master, data))
    delays, firsts, slow, total, pictures = [], [], [], 0, 0

    def read(end, wanted=None):
        """Reads until `end` or until `wanted()` is true for the screen."""
        global total, pictures
        while time.time() < end:
            if select.select([master], [], [], .005)[0]:
                data = os.read(master, 65536)
                total += len(data)
                pictures += data.count(b'\x1b[5n')
                screen.feed(data)
                if wanted and wanted(screen.show()):
                    return time.time()
        return None

    try:
        if view == 'echo':
            time.sleep(6)
            while select.select([master], [], [], 0)[0]:
                os.read(master, 65536)
            begin = time.time()
            while time.time() < begin + seconds:
                sent = time.time()
                os.write(master, b'k')
                os.read(master, 100)
                delays.append((time.time() - sent) * 1000)
                time.sleep(random.uniform(.6, 1.4))
            print(f'{label}: {len(delays)} keys, reaction ms median {quantile(delays, .5):.0f}, 95 % {quantile(delays, .95):.0f}, '
                  f'highest {max(delays):.0f} | computer: load {os.getloadavg()[0]:.2f}', flush=True)
            sys.exit()
        ready = read(time.time() + 20, lambda s: 'CONTROLLER_STATE' in s and 'Inspector' in s)
        assert ready, screen.show()
        os.write(master, b'R')
        assert read(time.time() + 5, lambda s: '● Recording' in s), screen.show()
        if view == 'plot':
            os.write(master, b'5')
            assert read(time.time() + 5, lambda s: 'Plot 1 of 4' in s), screen.show()
        if view == 'dash':
            os.write(master, b'6')
            assert read(time.time() + 5, lambda s: '1 of 3' in s), screen.show()
        if view == 'stream':
            for text, wanted in ((b'7', 'S starts a stream'), (b's', 'Start a stream'), (b'\x15127.0.0.1:23700', ':23700'),
                                 (b'\r', 'Enter starts the stream'), (b'\r', '✔ Streaming'), (b'f', 'Record the stream'),
                                 (b'\r', '● Recording 0:')):
                os.write(master, text)
                assert read(time.time() + 8, lambda s: wanted in s), screen.show()
        read(time.time() + 4)
        begin, key, row = time.time(), 0, 0
        total = pictures = 0
        names = [m for m in re.findall(r'(\w+);', re.sub(r'//.*', '', Path('assets/maps/cnc_registers.map').read_text()))]
        while time.time() < begin + seconds:
            key += 1
            if view in ('plot', 'stream'):
                opens = key % 2 == 1
                letter, title = (b'e', 'Traces of Plot 1') if view == 'plot' else (b'x', 'Channels of the stream')
                text, first = (letter, lambda s: title in s) if opens else (b'\r', lambda s: title not in s)
                wanted = (lambda s: '╝' in s) if opens else (lambda s: not any(c in s for c in '╔║╝'))
            elif view == 'dash':
                # The name, and a card at the bottom.
                n = key % 3
                text, first = b'n', lambda s: f'{n + 1} of 3' in s
                wanted = lambda s: first(s) and ['╭ Spindle ', '╭ Communication ', '╭ Flash memory '][n] in s
            else:
                # Down to the last row, then up.
                row = 14 - abs(14 - key % 28)
                text = b'\x1b[B' if row > 14 - abs(14 - (key - 1) % 28) else b'\x1b[A'
                first = lambda s: re.search(rf'││{names[row]} ', s)
                wanted = lambda s: first(s) and re.search(rf'Address  {row} ', s)
            os.write(master, text)
            sent, before = time.time(), total
            seen = read(sent + 20, first)
            firsts.append(((seen or 0) - sent) * 1000)
            if firsts[-1] > 290:
                slow.append(f'{firsts[-1]:.0f} ms at {sent - begin:.0f} s after {total - before} bytes')
            seen = seen if seen and wanted(screen.show()) else read(sent + 20, wanted)
            assert seen, f'no reaction to key {key} ({text}, row {row}) in 20 s:\n{screen.show()}'
            delays.append((seen - sent) * 1000)
            read(time.time() + random.uniform(.6, 1.4))
        # The age of the picture: after a pause of the plot, the rest of it comes.
        old = ''
        if view == 'plot':
            if key % 2:
                os.write(master, b'\r')
                read(time.time() + 2)
            ages = []
            for _ in range(5):
                os.write(master, b' ')
                start = last = time.time()
                screen_before = screen.show().split('╭ Traces')[0]
                while time.time() < last + 1.2:
                    read(time.time() + .02)
                    now = screen.show().split('╭ Traces')[0]
                    if now != screen_before:
                        screen_before, last = now, time.time()
                ages.append(last - start)
                os.write(master, b' ')
                read(time.time() + 3)
            old = f' | the plot is complete {quantile(ages, .5):.2f} s after a pause, longest {max(ages):.2f} s'
        # T5: the SSH connection ends during the recording.
        length = time.time() - begin
        client.kill()
        stopped, log = time.time(), f / 'dshub/logs/dshub-tui.log'
        while 'End:' not in log.read_text() and time.time() < stopped + 10:
            time.sleep(.02)
        ended = time.time() - stopped
        assert 'End:' in log.read_text(), 'the program did not end 10 s after the SSH client'
        time.sleep(.2)
        if view == 'stream':
            sys.path.insert(0, str(next(p for p in Path(__file__).resolve().parents if p.name == 'specs') / 'scripts'))
            from check_raw import check_raw
            packets, frames, lost, gaps = check_raw(next(f.glob('dshub/recordings/stream-*.dsraw')))
            # The simulated link changes the sequence of some UDP packets, also with
            # no DSHub program. DSHub does not use a late packet. So the count of
            # the kernel shows if the program was too slow; T9 checks each frame.
            udp = [l.split() for l in Path('/proc/net/snmp').read_text().splitlines() if l.startswith('Udp:')]
            dropped = int(udp[1][udp[0].index('RcvbufErrors')])
            old = f' | stream: {packets} packets in the file, {dropped} dropped at the socket, {lost} late'
            assert dropped == 0 and lost < packets / 500 and frames > seconds * 48000, old
        files = list(f.glob('dshub/recordings/recording-*.csv'))
        text = files[0].read_text()
        assert len(files) == 1 and text.endswith('\n'), files
        assert {l.count(',') for l in text.splitlines()} == {5}, 'a line of the recording is not complete'
        samples = text.count('\n') - 1
        assert not screen.unknown, screen.unknown
        with __import__('socket').create_connection(('127.0.0.1', 22009), 2) as c:
            c.sendall(struct.pack('<HHi', 1, 0, 0))
            c.settimeout(2)
            assert len(c.recv(8)) == 8, 'the emulator does not take the next client'
    finally:
        if view == 'stream':
            board.kill()
            board.wait()
        for p in (client, server, motion, emulator):
            p.terminate()
        for p in (client, server, motion, emulator):
            p.wait(10)
    load = os.getloadavg()[0]
    free = int(re.search(r'MemAvailable:\s+(\d+)', Path('/proc/meminfo').read_text())[1]) / 1024
    half = len(delays) // 2
    print(f'{label}: {len(delays)} keys, first reaction ms median {quantile(firsts, .5):.0f}, 95 % {quantile(firsts, .95):.0f}, '
          f'highest {max(firsts):.0f}, complete {quantile(delays, .5):.0f}, {quantile(delays, .95):.0f}, {max(delays):.0f} | median of the first half {quantile(delays[:half], .5):.0f}, '
          f'of the second {quantile(delays[half:], .5):.0f} | {total / length / 1000:.1f} KB/s, '
          f'{pictures / length:.1f} parts/s | SSH client stopped: end after {ended:.2f} s, {samples} samples in a complete file | '
          f'computer: load {load:.2f}, {free:.0f} MB available'
          + old + (f' | slow keys: {", ".join(slow)}' if slow else ''), flush=True)
