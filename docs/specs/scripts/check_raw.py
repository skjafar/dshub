"""A reader for .dsraw files that uses no DSHub code. record_load.py and hidden_window.py use it."""
import struct


def check_raw(path):
    """Reads each record. Returns packets, frames, lost packets, lost frames."""
    packets = frames = lost = gaps = 0
    sequence = index = None
    with path.open('rb') as f:
        assert f.read(8) == b'DSRAW001'
        f.read(8)
        while len(head := f.read(2)) == 2:
            size, = struct.unpack('<H', head)
            record = f.read(size)
            if len(record) < size:
                break  # DSHub was stopped during a write.
            if record[5] != 16:
                continue
            n, count, seq, first = struct.unpack_from('<HHIQ', record, 16)
            n &= 0x7FFF
            assert size == 36 + count * 64, size
            if sequence is not None:
                lost += seq - sequence
                gaps += first - index
            sequence, index = seq + 1, first + count * n
            packets += 1
            frames += count
    return packets, frames, lost, gaps
