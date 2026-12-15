"""Charge a guarded macOS job for the GPU mappings owned by its processes."""
import json
import os
import subprocess
import sys
import tempfile


MIB = 1024 * 1024


def usage(categories):
    # Wired pages can overlap dirty pages, or be the only charge for a
    # surface. Swapped bytes are already included in the dirty count.
    return sum(max(row["dirty"] + row["clean"], row.get("wired", 0))
               for name, row in categories.items()
               if name.startswith(("IOSurface", "IOAccelerator", "GPU Carveout")))


def assess(report, pids, limit):
    processes = {p["pid"]: p for p in report["processes"]}
    unit = report["bytes per unit"]
    measured = processes.keys() & pids
    amounts = {pid: usage(processes[pid]["categories"]) * unit for pid in measured}
    # The summary accounts for mappings shared by multiple members only once.
    # Never use an aggregate that includes a process outside the requested set.
    total = (usage(report["summary"]) * unit if processes.keys() <= pids
             else sum(amounts.values()))
    evidence = " ".join(f"{pid}({processes[pid]['name']})={amounts[pid]}B"
                        for pid in sorted(measured))
    return total > limit * MIB, f"{total} bytes, limit {limit} MiB, pids {evidence}"


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def measure(pids):
    # Sampling the tree and asking the kernel for its mappings can't be atomic.
    # A short-lived helper can disappear between them. Never pass an empty pid
    # list to footprint, nor silently charge a live, unmeasured process zero.
    for _ in range(2):
        pids = {p for p in pids if alive(p)}
        if not pids:
            return None
        with tempfile.NamedTemporaryFile() as output:
            result = subprocess.run(["/usr/bin/footprint", "-j", output.name, *map(str, sorted(pids))],
                                    stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=3)
            try:
                report = json.load(output)
            except ValueError:
                continue
        missing = pids.difference(p["pid"] for p in report["processes"])
        if not any(alive(pid) for pid in missing):
            return report
    raise RuntimeError(f"cannot measure GPU mappings for {sorted(pids)}: {result.stderr[:150]!r}")


if __name__ == "__main__":
    pids = set(map(int, sys.argv[2:]))
    try:
        report = measure(pids)
        if report is not None:
            over, evidence = assess(report, pids, int(sys.argv[1]))
            print(evidence)
            sys.exit(int(over))
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.TimeoutExpired) as error:
        print(error)
        sys.exit(2)
