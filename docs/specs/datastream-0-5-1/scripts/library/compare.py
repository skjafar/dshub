#!/usr/bin/env python3
"""Sends the same random requests to the real datastream.c and to the emulator
(--library 0.5), and compares each reply and the owner of Control.
Use: compare.py <datastream folder>. It uses no network."""
import contextlib, io, pathlib, random, struct, subprocess, sys, tempfile
here = pathlib.Path(__file__).resolve().parent
root = next(p for p in here.parents if (p / 'emulator').is_dir())
sys.path.insert(0, str(root / 'emulator'))
import dshub_emulator as d
lib = pathlib.Path(sys.argv[1])
work = tempfile.mkdtemp()
shim = work + '/shim'
subprocess.run(['gcc', '-std=gnu11', '-O1', '-w', f'-I{here}', f'-I{lib}/tests/host/mock', '-include', 'control_mock.h',
    f'-I{lib}/include', '-o', shim, str(here / 'shim.c'), *(f'{lib}/src/{f}.c' for f in ('datastream', 'dsRegisters', 'dsParameters')), '-lm'], check=True)
r = random.Random(1)
f32 = lambda x: struct.unpack('<i', struct.pack('<f', x))[0]
values = [0, 1, 2, 5, 103, -1, -5, 2**31 - 1, -2**31, f32(2.5), f32(-1.0), f32(float('nan')), f32(float('inf'))]
requests = []
for _ in range(200000):
    task = r.choice([1, 1, 2])
    if r.random() < .02:
        requests.append((1, -1, 0, 0)); continue
    kind = r.choice([0, 1, 2, 2, 3, 4, 4, 5, 6, 7, 42])
    address = {0: 64999, 5: r.choice([0, 7]), 6: r.choice([2, 4, 999]), 7: r.randrange(6)}.get(kind, r.choice([r.randrange(27), 9999]))
    requests.append((task, kind, address, r.choice(values)))
# Start both devices with the same writable values.
fixed = [(1, 5, 0, 1)] + [(1, 2, a, 7) for a in range(10, 15)] + [(1, 4, a, f32(1.5)) for a in range(25)]
requests = fixed + requests
out = subprocess.run([shim], input=''.join('%d %d %d %d\n' % q for q in requests), capture_output=True, text=True, check=True).stdout
real = [l.split() for l in out.splitlines() if l and (l[0] in '-l' or l[0].isdigit())]
dev = d.DSHubEmulator(library='0.5')
bad = {}
seen = {}
assert len(real) == len(requests), (len(real), len(requests))
with contextlib.redirect_stdout(io.StringIO()):
    for q, want in zip(requests, real):
        task, kind, address, value = q
        if kind < 0:
            if dev.system_registers.read(2) == 1: dev.system_registers.set_control_interface(0)
            got = ['lost', '0', '0']
        else:
            got = [str(x) for x in struct.unpack('<hHi', dev._process_packet(struct.pack('<HHi', kind, address, value), 'TCP' if task == 1 else 'UDP', ('', 0)))]
            if kind == 1 and address < 10: want = want[:2] + [got[2]] + want[3:]   # live values of the CNC
        got.append(str(dev.system_registers.read(2)))
        seen[(kind, got[0])] = seen.get((kind, got[0]), 0) + 1
        if got != want: bad.setdefault((kind, got[0], want[0]), (q, got, want))
print(len(requests), 'requests; type and status:', sorted(seen))
for k, v in bad.items(): print('DIFFERENT', k, v)
print('PASS' if not bad else 'FAIL'); sys.exit(bool(bad))
