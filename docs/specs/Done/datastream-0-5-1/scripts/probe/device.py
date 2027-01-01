"""A device with the rules of datastream 0.5.1.0 (dsTCP.c, datastream.c)."""
import select, socket, struct, sys, time
TCP, UDP, REFUSE = int(sys.argv[1]), int(sys.argv[2]), 'refuse' in sys.argv
owner = 0
regs = {}
def reply(d, me):
    global owner
    t, a, v = struct.unpack('<HHI', d)
    if t == 5:
        if REFUSE: r = (-6, a, 0)
        elif v == 0: r = (5 if owner else -6, a, 0); owner = 0
        else: owner = me; r = (5, a, 0)
        print(f'type5 value={v} from={me} owner={owner}', flush=True)
    elif t == 6: r = (1, a, owner if a == 2 else 0)
    elif t == 2:
        r = (-6, a, 0) if owner != me else (-10, a, 0) if v == 999 else (2, a, v)
        print(f'write from={me} owner={owner} status={r[0]}', flush=True)
    else: r = (1, a, 0)
    return struct.pack('<hHI', *r)
u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); u.bind(('', UDP))
l = socket.socket(); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); l.bind(('', TCP)); l.listen(2)
c = None
while True:
    for s in select.select([u, l] + ([c] if c else []), [], [])[0]:
        if s is u:
            d, w = u.recvfrom(64)
            if len(d) == 5:
                u.sendto(struct.pack('<IBBHI4sHH', 0xDEADBEEF, 2, 1, 0x200, 7, socket.inet_aton('10.9.0.1'), TCP, UDP) + bytes(8) + b'New board'.ljust(16, b'\0'), w)
            elif len(d) == 8: u.sendto(reply(d, 2), w)
        elif s is l:
            n = l.accept()[0]
            if c: time.sleep(.05); n.close(); print('second client refused', flush=True)
            else: c = n
        else:
            d = c.recv(8)
            if d: c.sendall(reply(d, 1))
            else:
                c.close(); c = None
                if owner == 1: owner = 0
                print(f'TCP client left, owner={owner}', flush=True)
