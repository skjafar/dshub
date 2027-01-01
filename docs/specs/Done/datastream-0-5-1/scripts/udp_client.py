#!/usr/bin/env python3
"""A different UDP client for `show_control.sh`. Usage: udp_client.py take|release|owner"""
import socket, struct, sys

NAMES = {0: 'no interface', 1: 'TCP', 2: 'UDP'}
REQUESTS = {'take': (5, 0, 2), 'release': (5, 0, 0), 'owner': (6, 2, 0)}
command = sys.argv[1].strip() if len(sys.argv) > 1 else ''
if command not in REQUESTS:
    sys.exit('Commands: take, release, owner')
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(1)
for request in (REQUESTS[command], REQUESTS['owner']):
    s.sendto(struct.pack('<HHi', *request), ('127.0.0.1', 22011))
    status, _, value = struct.unpack('<hHi', s.recv(8))
    if status < 0:
        print(f'The device refused it: status {status}')
print(f'Control: {NAMES.get(value, value)}')
