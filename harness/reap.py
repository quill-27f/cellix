"""Ends what a guarded job left running (guard.sh).

    python3 -I harness/reap.py TOP START GRACE

What counts: a process of this user, started at or after START (seconds since 1970), whose
program is one built in the worktree at TOP (under target/ or desktop/target/), run from there
or through a link elsewhere, as tests link it into their own folders. A test's server outlived
its folder that way for hours, twenty-five at once, each looking at git in a folder that wasn't
there. Each is given GRACE seconds to end by itself, as a server whose folder was removed does,
then asked to end and made to. Prints one line for each it ended: pid, folder it ran in, and
its command.

macOS keeps other processes' environments to themselves, so a mark set in the job's
environment can't be read back: the program it runs is what says whose it is.
"""
import json
import os
import signal
import subprocess
import sys
import time


def seconds(etime):
    """`ps`'s elapsed time, [[dd-]hh:]mm:ss, in seconds."""
    days = 0
    if "-" in etime:
        d, etime = etime.split("-", 1)
        days = int(d)
    total = 0
    for part in etime.split(":"):
        total = total * 60 + int(part)
    return days * 86400 + total


def lsof(pid, kind):
    """The path `lsof` gives for pid's `txt` (its program) or `cwd`."""
    out = subprocess.run(["lsof", "-a", "-p", str(pid), "-d", kind, "-Fn"],
                         capture_output=True, text=True).stdout
    for line in out.splitlines():
        if line.startswith("n"):
            return line[1:]
    return ""


def built_here(program, pid, places):
    # A link resolves to what it points at, as a test's link into its own folder does.
    if os.path.isabs(program) and os.path.exists(program):
        path = os.path.realpath(program)
    else:
        # Run through a name `ps` doesn't resolve, or from a file since removed: asked of
        # lsof only then, as every process started during a long job is looked at.
        path = os.path.realpath(lsof(pid, "txt") or "/")
    return any(path.startswith(p) for p in places)


def leftovers(top, start, spare):
    places = [os.path.join(os.path.realpath(top), t) + os.sep
              for t in ("target", os.path.join("desktop", "target"))]
    now = time.time()
    out = subprocess.run(["ps", "-A", "-o", "pid=,uid=,etime=,comm="],
                         capture_output=True, text=True).stdout
    found = []
    for line in out.splitlines():
        fields = line.split(None, 3)
        if len(fields) < 4:
            continue
        pid, uid, etime, program = int(fields[0]), int(fields[1]), fields[2], fields[3]
        if uid != os.getuid() or pid in spare:
            continue
        # Started before the job: not the job's.
        if now - seconds(etime) < start - 1:
            continue
        if built_here(program, pid, places):
            found.append(pid)
    return found


def descendants(pid):
    """pid's children, theirs and on, with their commands."""
    out = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,command="],
                         capture_output=True, text=True).stdout
    children = {}
    for line in out.splitlines():
        fields = line.split(None, 2)
        if len(fields) == 3:
            children.setdefault(int(fields[1]), []).append((int(fields[0]), fields[2]))
    found, queue = [], [pid]
    while queue:
        for child in children.get(queue.pop(), []):
            found.append(child)
            queue.append(child[0])
    return found


def named(socket):
    """The test that started a host, kept in a `.test` file beside its socket (the host writes
    it from CELLIX_TEST_NAME) or beside a folder it's in (a Desktop test's own cache, whose
    name stays in the run's cache when the folder goes with the test). Read as bytes, so a
    name that isn't UTF-8 can't stop the sweep."""
    path = os.path.splitext(socket)[0]
    while path and path != os.path.dirname(path):
        try:
            with open(path + ".test", "rb") as f:
                return f.read().decode("utf-8", "replace").strip()
        except OSError:
            pass
        path = os.path.dirname(path)
    return ""


def held(command):
    """What a Cellix session host was running, from the job beside its socket, and the test
    that started it: what names the test that left it."""
    words = command.split()
    if "session-host" not in words or words.index("session-host") + 1 >= len(words):
        return ""
    socket = words[words.index("session-host") + 1]
    said = []
    try:
        with open(os.path.splitext(socket)[0] + ".json", "rb") as f:
            job = json.load(f)
        said.append(f"holding: {' '.join(job.get('argv', []))} in {job.get('folder', '?')}")
    except (OSError, ValueError, AttributeError):
        pass
    # The folder alone didn't say which of Desktop's tests left two hosts running
    # (18 December 2026).
    test = named(socket)
    if test:
        said.append(f"started by test {test}")
    return ", ".join(said)


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def main():
    top, start, grace = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
    spare = {os.getpid(), os.getppid()}
    left = leftovers(top, start, spare)
    until = time.time() + grace
    while left and time.time() < until:
        time.sleep(0.25)
        left = [p for p in left if alive(p)]
    ended, tree = [], []
    for pid in left:
        command = subprocess.run(["ps", "-o", "command=", "-p", str(pid)],
                                 capture_output=True, text=True).stdout.strip()
        under = descendants(pid)
        said = command or "?"
        try:
            running = held(command)
        except Exception as e:  # what it held is only words in the log: it's ended all the same
            running = f"what it held couldn't be read: {e!r}"
        if running:
            said += f" ({running})"
        if under:
            said += " (running: " + "; ".join(c for _, c in under) + ")"
        ended.append((pid, lsof(pid, "cwd") or "?", said))
        # What runs under it goes with it: an agent under a host would outlive the host.
        tree += [pid] + [p for p, _ in under]
    for pid in tree:
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    until = time.time() + 2
    while any(alive(p) for p in tree) and time.time() < until:
        time.sleep(0.1)
    for pid in tree:
        if alive(pid):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
    for pid, cwd, command in ended:
        print(f"{pid}\t{cwd}\t{command}")


if __name__ == "__main__":
    main()
