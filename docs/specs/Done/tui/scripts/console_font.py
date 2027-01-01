#!/usr/bin/env python3
"""T10: which characters of the source files have no picture in a Linux console font.

Usage: console_font.py FONT.psfu.gz FILE...
"""
import gzip, struct, sys, unicodedata

data = gzip.open(sys.argv[1]).read()
have = set()
if data[:2] == b'\x36\x04':
    count, size, table = 512 if data[2] & 1 else 256, data[3], None
    at = 4 + count * size
    for value, in struct.iter_unpack('<H', data[at:]):
        if value < 0xFFFE:
            have.add(chr(value))
else:
    header, flags, count, size = struct.unpack_from('<IIII', data, 8)
    for entry in data[header + count * size:].split(b'\xff')[:count]:
        have.update(entry.split(b'\xfe')[0].decode('utf-8'))
used = {}
for name in sys.argv[2:]:
    for c in open(name, encoding='utf-8').read():
        if c > '\x7f':
            used[c] = used.get(c, 0) + 1
missing = sorted((c for c in used if c not in have and not '\u2800' <= c <= '\u28ff'), key=lambda c: -used[c])
print(f'{sys.argv[1].split("/")[-1]}: {len(have)} characters; missing: {" ".join(missing) or "none"}')
