#!/usr/bin/env python3
"""T7: the reaction of a key over a slow SSH connection (it needs the rig).

Usage: tui_ssh.py LABEL SECONDS ROUND_TRIP_MS KBIT COMMAND...

The command must show the next character of the row U+2460... after each key,
and can send `ESC ] 7777 ; TIME_MS BEL` in each frame, which gives the age of
the frame. COMMAND is one text for the remote shell.

The script starts its own sshd as the present user, with temporary keys, on
port 2222 of a network namespace that has only the local interface. No other
computer can reach it. The delay and the limit apply only to the SSH port, not
to the emulator.
"""
import fcntl, os, pty, random, re, select, statistics, struct, subprocess, sys, tempfile, termios, time
from pathlib import Path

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

label, seconds, command = sys.argv[1], float(sys.argv[2]), sys.argv[5]
quantile = lambda v, q: sorted(v)[round((len(v) - 1) * q)] if v else float('nan')

with tempfile.TemporaryDirectory(prefix='dshub-ssh-') as folder:
    f = Path(folder)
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
    emulator = subprocess.Popen([sys.executable, '-u', 'emulator/dshub_emulator.py', '--local'],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(.8)
    motion = subprocess.Popen([sys.executable, Path(__file__).with_name('cnc_motion.py')])
    server = subprocess.Popen(['/usr/bin/sshd', '-D', '-e', '-f', f / 'config'], stderr=(f / 'log').open('w'))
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
    delays, ages, total, frames, tail = [], [], 0, 0, b''
    begin = time.time() + 6  # the connection and the first full frame
    key, sent, next_key, lost = 0, None, begin, 0
    try:
        while time.time() < begin + seconds:
            if sent is None and time.time() >= next_key:
                key += 1
                os.write(master, b'k')
                sent = time.time()
            if not select.select([master], [], [], .005)[0]:
                continue
            data = os.read(master, 65536)
            now = time.time()
            text = tail + data
            requests = text.count(b'\x1b[5n')
            if requests:
                os.write(master, b'\x1b[0n' * requests)
            if now >= begin:
                total += len(data)
                for m in re.finditer(rb'\x1b\]7777;(\d+)\x07', text):
                    frames += 1
                    ages.append(now * 1000 - int(m[1]))
            if sent and chr(0x2460 + key % 20).encode() in text:
                delays.append((now - sent) * 1000)
                sent, next_key = None, now + random.uniform(.6, 1.4)
            # Keep only a part of a sequence that is not complete.
            cut = text.rfind(b'\x1b')
            tail = text[cut:] if cut >= 0 and len(text) - cut < 24 and not re.search(rb'[A-Za-z\x07]', text[cut + 2:]) else b''
        waiting = (time.time() - sent) * 1000 if sent else 0
    except OSError:
        sys.exit(f'{label}: the connection ended\n' + (f / 'log').read_text() + repr(text[-400:] if total else b''))
    finally:
        for p in (client, server, motion, emulator):
            p.terminate()
        for p in (client, server, motion, emulator):
            p.wait(10)
    third = len(ages) // 3
    load = os.getloadavg()[0]
    free = int(re.search(r'MemAvailable:\s+(\d+)', Path('/proc/meminfo').read_text())[1]) / 1024
    print(f'{label}: {len(delays)} keys, reaction ms median {quantile(delays, .5):.0f}, 95 % {quantile(delays, .95):.0f}, '
          f'highest {max(delays, default=float("nan")):.0f}, last key waits {waiting:.0f} | {total / seconds / 1000:.1f} KB/s, '
          f'{frames / seconds:.1f} frames/s | frame age ms first third {quantile(ages[:third], .5):.0f}, '
          f'last third {quantile(ages[-third:], .5):.0f} | '
          f'computer: load {load:.2f}, {free:.0f} MB available', flush=True)
