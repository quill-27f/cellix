#!/usr/bin/env python3
"""Prints numbered updates on a monotonic schedule after the gate opens.

    perf_producer.py <rate> <gate> <label> <rewrite|lines>"""
import os, sys, time

rate, gate, label, style = sys.argv[1:]
while not os.path.exists(gate):
    time.sleep(0.01)
period = round(1e9 / float(rate))
sequence, due = 0, time.monotonic_ns()
with open(f"{gate}.{label}", "wb", buffering=0) as trace:
    while True:
        now = time.monotonic_ns()
        if now < due:
            time.sleep((due - now) / 1e9)
            continue
        # A coalesced timer can wake late. Deliver the missed updates, with a bounded
        # burst after a long suspension or blocked write. Sequence gaps count dropped deadlines.
        skipped = max(0, (now - due) // period - 7)
        due += period * skipped
        sequence += skipped + 1
        line = f"bench-output-{sequence:08d}-{label}"
        update = (line + "\n" if style == "lines" else "\r" + line).encode()
        began = time.monotonic_ns()
        sys.stdout.buffer.write(update)
        sys.stdout.buffer.flush()
        ended = time.monotonic_ns()
        # Monotonic clocks can have a different epoch in each macOS process.
        # Use wall time only to align observations from separate processes.
        wall = time.time_ns()
        trace.write(f"{sequence} {wall} {ended - due} {ended - began}\n".encode())
        due += period
