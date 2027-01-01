"""Starts the stream devices of get_stream_boards.sh and loads the reference
client. Other scripts import this module."""

import importlib.util
import os
import pathlib
import socket
import subprocess
import time

HERE = pathlib.Path(__file__).resolve().parent
RIG_PORTS = {22009, 22011, 22012}      # the emulator, and the default stream port


def folder():
    """The folder of the library, given by DSHUB_DATASTREAM or the default."""
    cache = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    path = pathlib.Path(os.environ.get("DSHUB_DATASTREAM") or f"{cache}/dshub-datastream")
    if not (path / "bin/stream_board").exists():
        raise SystemExit(f"No stream devices in {path}: run get_stream_boards.sh first.")
    return path


def client():
    """The module test_stream.py of the library."""
    spec = importlib.util.spec_from_file_location("test_stream", folder() / "src/tools/test_stream.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def free_port():
    while True:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.bind(("127.0.0.1", 0))
            if s.getsockname()[1] not in RIG_PORTS:
                return s.getsockname()[1]


class Board:
    """One device on a free local port. `with Board("stream_board") as b:`"""

    def __init__(self, name):
        self.port = free_port()
        self.process = subprocess.Popen([folder() / "bin" / name, str(self.port)],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.process.stdout.readline()

    def say(self, command, wait=0.02):
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()
        time.sleep(wait)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.terminate()
        self.process.wait()
