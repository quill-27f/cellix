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
    for pid, resident in report.get("login_rss", {}).items():
        if pid in pids and pid not in measured:
            total += resident
            evidence += f" {pid}(login RSS)={resident}B"
    if "physical_plus_graphics" in report:
        evidence += " via libproc"
    for pid, charge in report.get("physical_plus_graphics", {}).items():
        if pid in pids:
            total += charge
            evidence += f" {pid}(physical+graphics)={charge}B"
    return total > limit * MIB, f"{total} bytes, limit {limit} MiB, pids {evidence}"


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def kernel_exited(pid):
    # sys/proc_info.h PROC_PIDT_SHORTBSDINFO. If there is no usable
    # status for a PID, keep it in the set that must be measured.
    if sys.platform != "darwin":
        return False
    import ctypes as c

    info = (c.c_uint32 * 16)()
    size = c.sizeof(info)
    # XNU proc_info.c uses a nonzero argument to include zombies.
    n = c.CDLL(None).proc_pidinfo(pid, 13, c.c_uint64(1), c.byref(info), size)
    if n != size or info[0] != pid:
        return False
    # SZOMB, or p_stat has gone away during PROC_FLAG_INEXIT.
    return info[3] == 5 or (info[3] == 0 and bool(info[8] & 4))


def unsampled_live(pids, login_rss=None):
    # kill(pid, 0) also succeeds for a child waiting to be reaped. Only pay
    # for ps when footprint misses a process, and require proof of exit.
    if not pids:
        return set()
    try:
        states = subprocess.run(
            ["/bin/ps", "-o", "pid=,state=,uid=,rss=,comm=", "-p", ",".join(map(str, pids))],
            capture_output=True, text=True, timeout=0.5)
    except subprocess.TimeoutExpired:
        # A saturated Mac can stall both footprint and ps. Ignore any
        # partial output and check each member in the kernel instead.
        return {pid for pid in pids if alive(pid) and not kernel_exited(pid)}
    # On macOS an exiting task can already have lost its address space
    # ("?NEs" for the session leader) before it becomes a zombie.
    gone = set()
    for line in states.stdout.splitlines():
        pid, state, *info = line.split(None, 4)
        pid = int(pid)
        if state.startswith("Z") or (state.startswith("?") and "E" in state):
            gone.add(pid)
        # macOS Ghostty starts shells through a root-owned /usr/bin/login.
        # footprint refuses this PID even when the shell is ours. Charge
        # its entire resident set and still measure both parent and child.
        elif (login_rss is not None and pid in pids and len(info) == 3
              and info[0] == "0" and info[2] == "/usr/bin/login" and int(info[1]) > 0):
            login_rss[pid] = int(info[1]) * 1024
    if login_rss:
        pids = pids.difference(login_rss)
    return {pid for pid in pids - gone if alive(pid)}


def process_charge(pid):
    # sys/resource.h rusage_info_v2 and sys/proc_info.h proc_regioninfo.
    # libproc reads these counters without opening a task port. Charge the
    # whole physical footprint (including compression), plus all IOKit,
    # IOSurface and IOAccelerator resident and swapped pages. This deliberately
    # double counts shared surfaces and includes CPU allocations on timeout.
    import ctypes as c
    import errno
    import struct

    lib = c.CDLL(None, use_errno=True)
    stats = (c.c_uint64 * 20)()
    if lib.proc_pid_rusage(pid, 2, c.byref(stats)) or not stats[9]:
        raise RuntimeError(f"cannot get physical footprint for {pid}")
    address = 0
    graphics = 0
    region = struct.Struct("=4IQ14I2Q")
    buf = c.create_string_buffer(region.size)
    while True:
        n = lib.proc_pidinfo(pid, 7, c.c_uint64(address), buf, region.size)
        if not n and address and c.get_errno() == errno.EINVAL:
            break  # no region at or above this address
        if n != region.size:
            raise RuntimeError(f"cannot measure memory regions for {pid}")
        fields = region.unpack(buf)
        start, size = fields[-2:]
        if start + size <= address:
            raise RuntimeError(f"invalid memory region for {pid}")
        address = start + size
        if fields[7] in (21, 88, 100):  # mach/vm_statistics.h VM_MEMORY_* tags
            graphics += fields[8] + fields[10]  # resident + swapped
    return stats[9] + graphics * os.sysconf("SC_PAGE_SIZE")


def conservative_report(pids, login_rss):
    charges = {}
    for pid in unsampled_live(pids, login_rss):
        try:
            charges[pid] = process_charge(pid)
        except RuntimeError:
            if unsampled_live({pid}, login_rss):
                raise
    return {"processes": [], "summary": {}, "bytes per unit": 1,
            "login_rss": login_rss, "physical_plus_graphics": charges}


def measure(pids):
    # Sampling the tree and asking the kernel for its mappings can't be atomic.
    # A short-lived helper can disappear between them. Never pass an empty pid
    # list to footprint, nor silently charge a live, unmeasured process zero.
    login_rss = {}
    def only_login():
        if login_rss:
            return {"processes": [], "summary": {}, "bytes per unit": 1, "login_rss": login_rss}
        return None

    for _ in range(2):
        pids = {p for p in pids if alive(p)}
        if not pids:
            return only_login()
        with tempfile.NamedTemporaryFile() as output:
            # Switch within one guard tick. Waiting three seconds can miss
            # an entire short renderer run when the system sampler stalls.
            try:
                result = subprocess.run(
                    ["/usr/bin/footprint", "-j", output.name, *map(str, sorted(pids))],
                    stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=0.5)
            except subprocess.TimeoutExpired:
                return conservative_report(pids, login_rss)
            try:
                report = json.load(output)
            except ValueError:
                pids = unsampled_live(pids, login_rss)
                if not pids:
                    return only_login()
                continue
        missing = pids.difference(p["pid"] for p in report["processes"])
        live = unsampled_live(missing, login_rss)
        if not live:
            if login_rss:
                report["login_rss"] = login_rss
            return report
        pids -= missing - live
    raise RuntimeError(f"cannot measure GPU mappings for {sorted(pids)}: {result.stderr[:150]!r}")


if __name__ == "__main__":
    fallback = sys.argv[2:3] == ["--libproc"]
    pids = set(map(int, sys.argv[3:] if fallback else sys.argv[2:]))
    try:
        report = conservative_report(pids, {}) if fallback else measure(pids)
        if report is not None:
            over, evidence = assess(report, pids, int(sys.argv[1]))
            print(evidence)
            sys.exit(int(over))
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.TimeoutExpired) as error:
        print(error)
        sys.exit(2)
