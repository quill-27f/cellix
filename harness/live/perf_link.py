#!/usr/bin/env python3
"""Measure a cell-tier edit over a local PTY with a configurable propagation delay.

    harness/guard.sh --label link -- python3 -I harness/live/perf_link.py target/release/cellix

Each exchange has one outstanding input. Deliver it after half the link delay, wait for
the completed frame containing its unique text, then deliver that frame after the other
half. Measure a raw echo exchange the same way. The report is a local simulation; it
excludes SSH encryption, packet loss, bandwidth limits and physical display latency.
"""
import argparse
import contextlib
import fcntl
import json
import math
import os
from pathlib import Path
import platform
import pty
import select
import signal
import struct
import sys
import tempfile
import termios
import time

FRAME_END = b"\x1b[?2026l"
ECHO = """import os, tty
tty.setraw(0)
os.write(1, b'ready!')
while data := os.read(0, 4096):
    os.write(1, data)
"""


@contextlib.contextmanager
def terminal(command, folder, env):
    pid, master = pty.fork()
    if pid == 0:
        try:
            os.chdir(folder)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
            os.execve(command[0], command, env)
        finally:
            os._exit(127)
    try:
        yield master
    finally:
        os.close(master)
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        deadline = time.monotonic() + 3
        while os.waitpid(pid, os.WNOHANG)[0] == 0:
            if time.monotonic() >= deadline:
                os.kill(pid, signal.SIGKILL)
                os.waitpid(pid, 0)
                break
            time.sleep(0.02)


def receive(master, marker, frame):
    pending = bytearray()
    deadline = time.monotonic() + 10
    while (remaining := deadline - time.monotonic()) > 0:
        if not select.select([master], [], [], remaining)[0]:
            break
        data = os.read(master, 65536)
        if not data:
            break
        pending.extend(data)
        start = pending.find(marker)
        if start >= 0 and (not frame or FRAME_END in pending[start + len(marker):]):
            return
        if len(pending) > 4_000_000:
            raise RuntimeError("more than 4 MB of unrelated terminal output")
    raise RuntimeError(f"no terminal response containing {marker!r}")


def sample(command, folder, env, delay, count, editor):
    with terminal(command, folder, env) as master:
        receive(master, b"link-note.txt" if editor else b"ready!", editor)
        samples = []
        for index in range(count + 1):
            # Insert each token on a new line so the renderer must paint its full text.
            marker = f"x{index:04d}y".encode()
            event = b"\x1b[200~" + marker + b"\n\x1b[201~" if editor else marker
            started = time.monotonic_ns()
            if delay:
                time.sleep(delay)
            os.write(master, event)
            receive(master, marker, editor)
            if delay:
                time.sleep(delay)
            if index:
                samples.append((time.monotonic_ns() - started) / 1_000_000)
    ordered = sorted(samples)
    return {name: round(ordered[math.ceil(q * count) - 1], 2)
            for name, q in (("p50_ms", .5), ("p95_ms", .95), ("p99_ms", .99), ("worst_ms", 1))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rtt-ms", type=float, default=100)
    parser.add_argument("--samples", type=int, default=30)
    args = parser.parse_args()
    if not math.isfinite(args.rtt_ms) or args.rtt_ms < 0 or args.samples < 1:
        parser.error("RTT must be nonnegative and samples positive")
    binary = str(args.binary.resolve(strict=True))
    result = {"transport": "local delayed PTY", "tier": "cells", "binary": binary,
              "platform": platform.platform(), "samples": args.samples, "runs": []}
    for rtt in dict.fromkeys([0, args.rtt_ms]):
        with tempfile.TemporaryDirectory(prefix="cxlink-", dir="/tmp") as folder:
            note = Path(folder, "link-note.txt")
            note.write_text("A temporary note.\n", encoding="utf-8")
            env = {"HOME": folder, "XDG_CACHE_HOME": folder + "/cache", "PATH": os.defpath,
                   "TERM": "xterm-256color", "LANG": "en_US.UTF-8", "CELLIX_TIER": "cells"}
            if rtt:
                env["SSH_TTY"] = "/dev/pts/simulated"
            delay = rtt / 2000
            control = sample([sys.executable, "-I", "-c", ECHO], folder, env, delay,
                             args.samples, False)
            edit = sample([binary, note.name], folder, env, delay, args.samples, True)
            result["runs"].append({"configured_rtt_ms": rtt, "raw_echo": control,
                                   "edit_to_received_frame": edit})
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
