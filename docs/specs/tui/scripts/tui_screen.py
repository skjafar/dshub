"""A small terminal for the test scripts: it keeps the cells of the screen."""
import re


class Screen:
    def __init__(self, width, height, reply):
        """`reply` gets the answers to status requests."""
        self.width, self.height, self.reply = width, height, reply
        self.cells, self.x, self.y = {}, 0, 0
        # The normal screen, its text, and output that the program must not send.
        self.normal, self.text, self.unknown, self.rest = True, '', set(), b''

    def feed(self, data):
        data = self.rest + data
        self.rest = b''
        while data:
            if data[0] == 0x1b:
                m = re.match(rb'\x1b\[([?0-9;]*)([@-~])', data)
                if not m:
                    if len(data) < 16:
                        self.rest = data
                        return
                    self.unknown.add(data[:8])
                    data = data[1:]
                    continue
                data = data[m.end():]
                self.sequence(m[0], m[1].decode(), m[2].decode())
                continue
            n = 1 if data[0] < 0x80 else 2 if data[0] < 0xe0 else 3 if data[0] < 0xf0 else 4
            if len(data) < n:
                self.rest = data
                return
            c, data = data[:n].decode(errors='replace'), data[n:]
            if self.normal:
                self.text += c
            elif c < ' ':
                self.unknown.add(c.encode())
            else:
                self.cells[(self.x, self.y)] = c
                self.x += 1

    def sequence(self, all, p, kind):
        if kind == 'H':
            y, x = (int(n or 1) for n in (p.split(';') + ['1'])[:2]) if p else (1, 1)
            self.x, self.y = x - 1, y - 1
        elif kind == 'J':
            self.cells = {}
        elif kind == 'n' and p == '5':
            self.reply(b'\x1b[0n')
        elif p == '?1049':
            self.normal = kind == 'l'
        elif kind != 'm' and p not in ('?25', '?2004'):
            self.unknown.add(all)

    def show(self):
        return '\n'.join(''.join(self.cells.get((x, y), ' ') for x in range(self.width)).rstrip()
                         for y in range(self.height))
