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


def unsampled_live(pids):
    # kill(pid, 0) also succeeds for a child waiting to be reaped. Only pay
    # for ps when footprint misses a process, and require proof of exit.
    if not pids:
        return set()
    states = subprocess.run(["/bin/ps", "-o", "pid=,state=", "-p", ",".join(map(str, pids))],
                            capture_output=True, text=True, timeout=3)
    # On macOS an exiting task can already have lost its address space
    # ("?NEs" for the session leader) before it becomes a zombie.
    gone = {int(pid) for pid, state in map(str.split, states.stdout.splitlines())
            if state.startswith("Z") or (state.startswith("?") and "E" in state)}
    return {pid for pid in pids - gone if alive(pid)}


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
                pids = unsampled_live(pids)
                if not pids:
                    return None
                continue
        missing = pids.difference(p["pid"] for p in report["processes"])
        live = unsampled_live(missing)
        if not live:
            return report
        pids -= missing - live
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
