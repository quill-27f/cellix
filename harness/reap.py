"""Ends what a guarded job left running (guard.sh).

    python3 -I harness/reap.py sweep --top TOP --start S --end E --grace G
                                     [--group PGID] [--leader-start T] [--own FOLDER]
    python3 -I harness/reap.py started PID

What counts: a process of this user, started during the job, whose program is one built in the
worktree at TOP (under target/ or desktop/target/), run from there or through a link elsewhere,
as tests link it into their own folders. A test's server outlived its folder that way for
hours, twenty-five at once, each looking at git in a folder that wasn't there.

A process is signalled only once it's proven the job's, from what one read of it says, and only
while it's still that process (Codex's reaper review):

- It started once the job had (T, the job's first process's start as `started` gave it to the
  guard, or else S) and it's in the job's process group, PGID, the one the guard's child led.
  That's proof only while the group is still the job's: no process has that number but the
  job's first, as recorded, and, as a group's number can't be taken while anyone is in it, the
  process started before the job ended (E). A process in a group taken by another since isn't
  signalled, and is said as unsure.
- Or its folder, or one of its arguments, is in FOLDER, the run's own (harness/x's), by whole
  path components, as a host started apart, in a launchd job or session of its own, names its
  socket there. Only a folder given in full that is this user's, and no one else's to read or
  write, is one.
- Or its parent is proven, was read the same before and after it, and started before it: a
  parent replaced by another meanwhile proves nothing.

What runs under a proven program goes with it, each process once. Before TERM and again before
KILL each is read again, by its start to the microsecond and its program, and a number another
process has now isn't signalled. Anything that can't be told (a read that failed, a process
that changed while it was read, a group taken since, one that outlived KILL) is never
signalled, and is said as unsure, which fails the job, so a person looks. One built here that
nothing ties to the job, as a program a person started by hand from the worktree or a peer
job's, is said and left alone. macOS keeps other processes' environments to themselves, even a
child's, so a mark set in the job's environment can't be read back.

Each proven program is given G seconds to end by itself first, as a server whose folder was
removed does.

Prints a line for each: `ended`, `unsure` or `unowned`, its pid, the folder it ran in and what
it ran. Exits 3 if processes couldn't be listed: what's running is unknown, not nothing.
"""
import argparse
import json
import os
import signal
import stat
import struct
import sys
import time
from typing import NamedTuple


class Unlisted(Exception):
    """Processes couldn't be listed: what's running is unknown, not nothing."""


class Unsure(Exception):
    """A process couldn't be read, though it may be there."""


class Proc(NamedTuple):
    """What one read of a process says: its number, parent, group, user and start, to the
    microsecond, which a process given its number since can't share."""
    pid: int
    ppid: int
    pgid: int
    uid: int
    start: tuple


class Details(NamedTuple):
    exe: str
    cwd: str
    argv: list


def started(proc):
    return proc.start[0] + proc.start[1] / 1e6


class MacOS:
    """The system's own reads of a process (libproc and sysctl), each one call: no ps or lsof
    to wait on, and no listing that gives one process's group and another's start."""

    PIDTBSDINFO, PIDVNODEPATHINFO = 3, 9
    BSDINFO, VNODEPATHINFO, VNODE_INFO = 136, 2352, 152
    ZOMBIE = 5
    ESRCH, EPERM = 3, 1

    def __init__(self):
        import ctypes
        import ctypes.util
        self.c = ctypes
        self.lib = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
        self.libc = ctypes.CDLL(ctypes.util.find_library("c"), use_errno=True)

    def _failed(self, pid, what):
        # Gone, or another user's (nothing of theirs is the job's or could be signalled), is
        # None; anything else can't be told.
        errno = self.c.get_errno()
        if errno in (self.ESRCH, self.EPERM):
            return None
        raise Unsure(f"reading pid {pid}'s {what} failed, errno {errno}")

    def pids(self):
        c = self.c
        n = self.lib.proc_listallpids(None, 0)
        if n <= 0:
            raise Unlisted(f"proc_listallpids failed, errno {c.get_errno()}")
        arr = (c.c_int * (n * 2))()
        got = self.lib.proc_listallpids(arr, c.sizeof(arr))
        if got <= 0:
            raise Unlisted(f"proc_listallpids failed, errno {c.get_errno()}")
        return [p for p in arr[:got] if p > 0]

    def info(self, pid):
        buf = self.c.create_string_buffer(self.BSDINFO)
        n = self.lib.proc_pidinfo(pid, self.PIDTBSDINFO, self.c.c_uint64(0), buf, self.BSDINFO)
        if n <= 0:
            return self._failed(pid, "details")
        if n != self.BSDINFO:
            raise Unsure(f"reading pid {pid} gave {n} bytes")
        f = struct.unpack_from("<12I16s32s5Ii2Q", buf.raw)
        if f[1] == self.ZOMBIE:
            return None
        return Proc(f[3], f[4], f[15], f[5], (f[20], f[21]))

    def exe(self, pid):
        buf = self.c.create_string_buffer(4096)
        if self.lib.proc_pidpath(pid, buf, 4096) <= 0:
            return self._failed(pid, "program")
        return os.fsdecode(buf.value)

    def cwd(self, pid):
        buf = self.c.create_string_buffer(self.VNODEPATHINFO)
        n = self.lib.proc_pidinfo(pid, self.PIDVNODEPATHINFO, self.c.c_uint64(0), buf,
                                  self.VNODEPATHINFO)
        if n <= 0:
            return self._failed(pid, "folder")
        if n != self.VNODEPATHINFO:
            raise Unsure(f"reading pid {pid}'s folder gave {n} bytes")
        return os.fsdecode(buf.raw[self.VNODE_INFO:self.VNODE_INFO + 1024].split(b"\0")[0])

    def argv(self, pid):
        c = self.c
        mib = (c.c_int * 3)(1, 49, pid)  # CTL_KERN, KERN_PROCARGS2
        size = c.c_size_t(0)
        buf = None
        if self.libc.sysctl(mib, 3, None, c.byref(size), None, 0) == 0:
            buf = c.create_string_buffer(size.value)
            if self.libc.sysctl(mib, 3, buf, c.byref(size), None, 0) != 0:
                buf = None
        if buf is None:
            errno = c.get_errno()
            if self.info(pid) is None:
                return None
            raise Unsure(f"reading pid {pid}'s arguments failed, errno {errno}")
        raw = buf.raw[:size.value]
        if len(raw) < 4:
            raise Unsure(f"pid {pid}'s arguments were cut short")
        argc = struct.unpack_from("<i", raw)[0]
        rest = raw[4:].partition(b"\0")[2].lstrip(b"\0")
        return [os.fsdecode(a) for a in rest.split(b"\0")[:argc]]

    def kill(self, pid, sig):
        os.kill(pid, sig)


class Snapshot(NamedTuple):
    procs: dict      # pid -> Proc, read the same twice, its details between
    details: dict    # pid -> Details, for this user's processes started during the job
    unsure: dict     # pid -> why it couldn't be told
    changed: dict    # pid -> Proc first read, for a number another process took meanwhile


def snapshot(system, me, since):
    """Every process read, then the details of this user's started since the job, then each
    read again: one read the same twice was that process throughout, so a parent a child named
    in between was that process."""
    first, unsure = {}, {}
    for pid in system.pids():
        try:
            proc = system.info(pid)
        except Unsure as e:
            unsure[pid] = str(e)
            continue
        if proc is not None:
            first[pid] = proc
    details = {}
    for pid, proc in first.items():
        if proc.uid != me or started(proc) < since:
            continue
        try:
            exe = system.exe(pid)
            cwd = system.cwd(pid) if exe is not None else None
            argv = system.argv(pid) if cwd is not None else None
        except Unsure as e:
            unsure[pid] = str(e)
            continue
        if argv is not None:
            details[pid] = Details(exe, cwd, argv)
    procs, changed = {}, {}
    for pid, proc in first.items():
        try:
            again = system.info(pid)
        except Unsure as e:
            unsure[pid] = str(e)
            continue
        if again == proc:
            procs[pid] = proc
        elif again is not None:
            changed[pid] = proc
    return Snapshot(procs, {p: d for p, d in details.items() if p in procs}, unsure, changed)


def private_folder(own, me):
    """The run's own folder as a path may name it, as given and resolved (/tmp is /private/tmp
    on macOS), if it's given in full and is this user's, no one else's to read or write: one
    shared, relative or someone else's owns nothing."""
    if not own or not os.path.isabs(own):
        return []
    try:
        st = os.lstat(own)
    except OSError:
        return []
    if not stat.S_ISDIR(st.st_mode) or st.st_uid != me or st.st_mode & 0o077 \
            or os.path.realpath(own) == "/":
        return []
    return sorted({os.path.normpath(own), os.path.realpath(own)})


def within(path, folders):
    """Whether `path`, given in full, is one of `folders` or in one, by whole components."""
    if not path or not os.path.isabs(path):
        return False
    path = os.path.normpath(path)
    return any(path == f or path.startswith(f + os.sep) for f in folders)


class Job(NamedTuple):
    top: str
    start: float
    end: float
    group: object        # int, or None
    leader_start: object  # (seconds, microseconds), or None
    own: list
    me: int

    def built_here(self, exe):
        places = [os.path.join(os.path.realpath(self.top), t)
                  for t in ("target", os.path.join("desktop", "target"))]
        return within(os.path.realpath(exe), places)


class Verdict(NamedTuple):
    tops: dict       # pid -> its tree, itself first: built here, proven the job's
    unsure: dict     # pid -> why it may be the job's but can't be told: never signalled
    unowned: list    # pids built here, started during the job, that nothing ties to it


def judge(snap, job):
    """Which of what's running is proven the job's, from one snapshot."""
    procs, details = snap.procs, snap.details

    def candidate(pid):
        d = details.get(pid)
        return d is not None and job.built_here(d.exe)

    during = {pid for pid, p in procs.items() if p.uid == job.me and started(p) >= job.start}
    # The group is the job's while its number is the job's first process's still, or no one's:
    # a group's number can't be taken while anyone is in it.
    group, why_not = job.group, ""
    if group is not None:
        if group in snap.unsure or group in snap.changed:
            why_not = "the job's group number couldn't be told"
        elif group in procs and (job.leader_start is None
                                 or procs[group].start != job.leader_start):
            why_not = "the job's group number is another process's now"
    proven, unsure = set(), {}
    for pid in during:
        p = procs[pid]
        if group is not None and p.pgid == group:
            if not why_not and started(p) <= job.end:
                proven.add(pid)
                continue
            unsure[pid] = why_not or "it joined the job's group after the job ended"
        d = details.get(pid)
        if d is not None and (within(d.cwd, job.own) or any(within(a, job.own) for a in d.argv)):
            proven.add(pid)
    children = {}
    for pid in during:
        children.setdefault(procs[pid].ppid, []).append(pid)
    queue = list(proven)
    while queue:
        parent = queue.pop()
        for child in children.get(parent, []):
            if child not in proven and procs[child].start >= procs[parent].start:
                proven.add(child)
                queue.append(child)
    unsure = {pid: why for pid, why in unsure.items() if pid not in proven and candidate(pid)}
    # What may be the job's but couldn't be read, or changed while it was.
    for pid, why in snap.unsure.items():
        unsure.setdefault(pid, f"it couldn't be read: {why}")
    for pid, was in snap.changed.items():
        if was.uid == job.me and started(was) >= job.start \
                and ((group is not None and was.pgid == group) or was.ppid in proven):
            unsure.setdefault(pid, "it changed while it was read")

    def under_a_candidate(pid):
        parent, seen = procs[pid].ppid, set()
        while parent in proven and parent not in seen:
            if candidate(parent):
                return True
            seen.add(parent)
            parent = procs[parent].ppid
        return False

    tops = {}
    for pid in proven:
        if candidate(pid) and not under_a_candidate(pid):
            tree, queue = [pid], [pid]
            while queue:
                for child in children.get(queue.pop(), []):
                    if child in proven and child not in tree:
                        tree.append(child)
                        queue.append(child)
            tops[pid] = tree
    unowned = sorted(pid for pid in during
                     if candidate(pid) and pid not in proven and pid not in unsure)
    return Verdict(tops, unsure, unowned)


def check(system, pid, proc, exe):
    """Whether pid is still the process read: `same`, `gone` (it ended, whatever has its
    number now), or `unsure`."""
    try:
        now = system.info(pid)
        if now is None or now.start != proc.start:
            return "gone"
        path = system.exe(pid)
        again = system.info(pid)
    except Unsure:
        return "unsure"
    if again is None or again.start != proc.start:
        return "gone"
    return "same" if path == exe else "unsure"


def end(system, found, wait=2.0):
    """Asks each of `found`, pid -> (Proc, exe), to end, then makes those that haven't,
    signalling each only while a read just before says it's still that process. Returns pid ->
    `gone` (seen to end) or `unsure` (not signalled, or outlived KILL)."""
    outcome = {}

    def signal_if_same(pid, sig):
        state = check(system, pid, *found[pid])
        if state == "same":
            try:
                system.kill(pid, sig)
                return True
            except ProcessLookupError:
                state = "gone"
            except OSError:
                state = "unsure"
        outcome[pid] = state
        return False

    def settle(pids):
        until = time.time() + wait
        running = list(pids)
        while running:
            for pid in list(running):
                state = check(system, pid, *found[pid])
                if state != "same":
                    outcome[pid] = state
                    running.remove(pid)
            if not running or time.time() >= until:
                break
            time.sleep(0.1)
        return running

    left = settle([pid for pid in found if signal_if_same(pid, signal.SIGTERM)])
    for pid in settle([pid for pid in left if signal_if_same(pid, signal.SIGKILL)]):
        outcome[pid] = "unsure"
    return outcome


MOST = 512
# The most of a job description read: one longer is left unread.
MOST_JOB = 64 * 1024


def bounded(path, most):
    """A regular file's bytes, at most `most` of them, or None: opened without blocking or
    following a link, so a pipe or a device there can't hold the sweep up, and read only so
    far, so nothing there can fill memory or the log. A file longer than that is None too."""
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    except OSError:
        return None
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            return None
        data, more = os.read(fd, most), os.read(fd, 1)
    except OSError:
        return None
    finally:
        os.close(fd)
    return data if not more else None


def marker(path):
    """The first line of a `.test` file, if it's a regular file, read no further than MOST."""
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    except OSError:
        return ""
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            return ""
        data = os.read(fd, MOST)
    except OSError:
        return ""
    finally:
        os.close(fd)
    lines = data.decode("utf-8", "replace").splitlines()
    return lines[0].strip() if lines else ""


def named(socket):
    """The test that started a host. Looked for in two places only: beside its socket, where
    the host writes it from CELLIX_TEST_NAME, and beside a Desktop test's own cache, in the
    run's cache, where it stays when the cache goes with the test. That cache is the folder
    the socket's path names as `<cache>/cellix/sessions/<project>/<socket>`."""
    beside = marker(os.path.splitext(socket)[0] + ".test")
    if beside:
        return beside
    sessions = os.path.dirname(os.path.dirname(socket))
    cellix = os.path.dirname(sessions)
    cache = os.path.dirname(cellix)
    if (os.path.basename(sessions), os.path.basename(cellix)) != ("sessions", "cellix") \
            or not os.path.basename(cache).startswith(".cache"):
        return ""
    return marker(cache + ".test")


def held(argv):
    """What a Cellix session host was running, from the job beside its socket, and the test
    that started it: what names the test that left it."""
    if "session-host" not in argv or argv.index("session-host") + 1 >= len(argv):
        return ""
    socket = argv[argv.index("session-host") + 1]
    said = []
    # Read as the name is, without waiting and only so far (Codex's batch 7 review, 3).
    data = bounded(os.path.splitext(socket)[0] + ".json", MOST_JOB)
    try:
        job = json.loads(data) if data is not None else None
        said.append(f"holding: {' '.join(job.get('argv', []))} in {job.get('folder', '?')}")
    except (ValueError, AttributeError, TypeError):
        pass
    # The folder alone didn't say which of Desktop's tests left two hosts running
    # (18 December 2026).
    test = named(socket)
    if test:
        said.append(f"started by test {test}")
    return ", ".join(said)


def one_line(text):
    """A log record's field: on one line, with no tab to split it."""
    return "".join(" " if c < " " or c == "\x7f" else c for c in text)


def sweep(system, job, grace, settle=2.0):
    """What the job left: (what, pid, folder, said) for each, ended only where it's proven the
    job's."""
    first_snap = snapshot(system, job.me, job.start)
    first = judge(first_snap, job)
    snap, verdict = first_snap, first
    if first.tops:
        # Time to end by themselves; then what's signalled is proven from what runs then.
        until = time.time() + grace
        tops = {pid: first_snap.procs[pid] for pid in first.tops}
        while tops and time.time() < until:
            time.sleep(0.25)
            tops = {pid: p for pid, p in tops.items()
                    if check(system, pid, p, first_snap.details[pid].exe) != "gone"}
        if tops:
            snap = snapshot(system, job.me, job.start)
            verdict = judge(snap, job)
        else:
            verdict = Verdict({}, first.unsure, first.unowned)

    def said_of(pid):
        for s in (snap, first_snap):
            if pid in s.details:
                d = s.details[pid]
                return d.cwd or "?", " ".join(d.argv) or d.exe
        return "?", "?"

    lines, seen = [], set()
    if verdict.tops:
        found = {pid: (snap.procs[pid], snap.details[pid].exe if pid in snap.details else None)
                 for tree in verdict.tops.values() for pid in tree}
        # One whose program wasn't read is checked by that read alone, and isn't signalled.
        outcome = end(system, {p: f for p, f in found.items() if f[1] is not None}, settle)
        for pid, f in found.items():
            if f[1] is None:
                outcome[pid] = "unsure"
        for top, tree in verdict.tops.items():
            cwd, said = said_of(top)
            try:
                running = held(snap.details[top].argv)
            except Exception as e:  # what it held is only words in the log
                running = f"what it held couldn't be read: {e!r}"
            if running:
                said += f" ({running})"
            if len(tree) > 1:
                said += " (running: " + "; ".join(said_of(p)[1] for p in tree[1:]) + ")"
            unseen = [str(p) for p in tree if outcome.get(p) != "gone"]
            if unseen:
                said += f" (not seen to end: {' '.join(unseen)})"
            lines.append(("unsure" if unseen else "ended", top, cwd, said))
            seen.update(tree)
    for v in (verdict, first):
        for pid, why in v.unsure.items():
            if pid not in seen:
                seen.add(pid)
                cwd, said = said_of(pid)
                lines.append(("unsure", pid, cwd, f"{said} (not ended: {why})"))
    for v in (verdict, first):
        for pid in v.unowned:
            if pid not in seen:
                seen.add(pid)
                cwd, said = said_of(pid)
                lines.append(("unowned", pid, cwd, said))
    return lines


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "started":
        # The job's first process's start, for the guard to give the sweep: nothing if it's
        # gone already.
        try:
            proc = MacOS().info(int(sys.argv[2]))
        except Unsure:
            proc = None
        if proc is not None:
            print(f"{proc.start[0]}.{proc.start[1]:06d}")
        return
    a = argparse.ArgumentParser()
    a.add_argument("what", choices=["sweep"])
    a.add_argument("--top", required=True)
    a.add_argument("--start", type=float, required=True)
    a.add_argument("--end", type=float, required=True)
    a.add_argument("--grace", type=float, default=10)
    a.add_argument("--group", default="")
    a.add_argument("--leader-start", default="")
    a.add_argument("--own", default="")
    args = a.parse_args()
    leader = None
    if args.leader_start:
        sec, _, usec = args.leader_start.partition(".")
        leader = (int(sec), int(usec or 0))
    me = os.getuid()
    job = Job(args.top, leader[0] + leader[1] / 1e6 if leader else args.start, args.end,
              int(args.group) if args.group else None, leader, private_folder(args.own, me), me)
    for what, pid, cwd, said in sweep(MacOS(), job, args.grace):
        print(f"{what}\t{pid}\t{one_line(cwd)}\t{one_line(said)}")


if __name__ == "__main__":
    try:
        main()
    except Unlisted as e:
        print(f"reap.py: couldn't look for what was left running: {e}", file=sys.stderr)
        sys.exit(3)
