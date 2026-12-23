"""Finds what a guarded job left running, and says it (guard.sh). It never signals anything.

    python3 -I harness/reap.py sweep --top TOP --start S --end E --grace G
                                     [--group PGID] [--leader-start T] [--own FOLDER]
    python3 -I harness/reap.py started PID

What counts: a process of this user, started during the job, whose program is one built in the
worktree at TOP (under target/ or desktop/target/), run from there or through a link elsewhere,
as tests link it into their own folders. A test's server outlived its folder that way for
hours, twenty-five at once, each looking at git in a folder that wasn't there.

Each is said with its pid, when it started, the folder it ran in, what it ran, the test that
started it where that can be read, and the command that ends it, for a person or agent to run
deliberately: only for what the last look read the same twice, as a number that changed while
read is another process's, and one that couldn't be read may be anyone's; those are said, to be
looked at before they're ended. Nothing is signalled here: three rounds of Codex's reviews (of b0e8a9c5, 608d6aa6
and c4ee578d) found ways to signal a process that wasn't the job's, as a process can be told
apart from one given its number only up to the moment before a signal, never through it. A leak
is a test's bug, fixed where it starts.

Whose a process is decides only whether it fails the job:

- `left`, the job's: it started once the job had (T, the job's first process's start as
  `started` gave it to the guard, or else S) and before it ended (E), and it's in the job's
  process group, PGID, while that group is still the job's (no process has that number but the
  job's first, as recorded), or its folder or one of its arguments is in FOLDER, the run's own
  (harness/x's), by whole path components, as a host started apart names its socket there. Or
  it's under one of those, through a parent read the same before and after it and started
  before it. Proven once, it stays so while the same process runs, though its parent ends.
- `unsure`, which may be the job's and can't be told: in the job's group with that number now
  another's, or joined after the job ended; a read that failed, or a process that changed while
  it was read; one in the job's group or under the job's whose program couldn't be read. What a
  look found unsure stays so while the same process runs, though a later look can't tell.
- `unowned`: built here and started during the job, but nothing ties it to the job, as a program
  a person started by hand from the worktree. Said, and doesn't fail the job.
- `unread`: nothing of it could be read, neither its program nor its folder, and it's outside the
  job's group with no parent proven the job's: nothing ties it to the job, as another session's
  process caught starting. Said, and doesn't fail the job.

What's running is looked at again until it has all ended, or for G seconds, as a server whose
folder was removed ends by itself; what the last look finds is said. macOS keeps other
processes' environments to themselves, even a child's, so a mark set in the job's environment
can't be read back.

Prints a line for each: `left`, `unsure`, `unread` or `unowned`, its pid, when it started, its folder, the
command that ends it (and what runs under it), or `-`, and what it ran. Exits 3 if processes
couldn't be listed: what's running is unknown, not nothing; and 1, past G and two minutes, if a
look never ends.
"""
import argparse
import faulthandler
import json
import os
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

    def _failed(self, pid, what, again=True):
        # Gone, or another user's (nothing of theirs is the job's), is
        # None; anything else can't be told. A process ending as it's read fails a read of its
        # program or folder with ENOENT, not ESRCH: one gone, or a zombie, when read again is
        # gone (claude-ports' verify, "reading pid 40987's program failed, errno 2"), and one
        # still there is unsure as before.
        errno = self.c.get_errno()
        if errno in (self.ESRCH, self.EPERM):
            return None
        if again and self.info(pid) is None:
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
            return self._failed(pid, "details", again=False)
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


class Snapshot(NamedTuple):
    procs: dict      # pid -> Proc, read the same twice, its details between
    details: dict    # pid -> Details, for this user's processes started during the job
    unsure: dict     # pid -> why it couldn't be told
    changed: dict    # pid -> Proc first read, for a number another process took meanwhile
    undetailed: set  # this user's, started during the job, read the same twice, details unread
    programs: dict = {}  # pid -> Partial: what was read of one this user's, the unsure's too


class Partial(NamedTuple):
    """What a look read of a process before a read of it failed: its first read, its program,
    and its folder where that was read. Its program is None where only its folder was. With
    neither read, its arguments, where they were: what may still name the run's own folder."""
    proc: Proc
    exe: object  # str, or None where it wasn't read
    cwd: object  # str, or None where it wasn't read
    argv: object = None  # list, where only they were read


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
    details, programs = {}, {}
    for pid, proc in first.items():
        if proc.uid != me or started(proc) < since:
            continue
        exe = cwd = None
        try:
            exe = system.exe(pid)
            cwd = system.cwd(pid) if exe is not None else None
            argv = system.argv(pid) if cwd is not None else None
        except Unsure as e:
            unsure[pid] = str(e)
            if exe is None:
                # Its program unread, its folder may still say it's elsewhere: another run's,
                # whose program was removed as it ran (claude-harness' verify of 129f0c39).
                try:
                    cwd = system.cwd(pid)
                except Unsure:
                    pass
            if exe is None and cwd is None:
                # Neither read, its arguments may still name the run's own folder, as a server
                # whose folder its test took away did (claude-desk's #107 verify).
                try:
                    partial_argv = system.argv(pid)
                except Unsure:
                    partial_argv = None
                if partial_argv:
                    programs[pid] = Partial(proc, None, None, partial_argv)
            continue
        finally:
            if exe is not None or cwd is not None:
                programs[pid] = Partial(proc, exe, cwd)
        if argv is not None:
            details[pid] = Details(exe, cwd, argv)
        else:
            details[pid] = None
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
    # Read the same twice with its details unread between: there, and of no program known
    # (Codex's c4ee578d review, 4).
    undetailed = {p for p, d in details.items() if d is None and p in procs}
    return Snapshot(procs, {p: d for p, d in details.items() if p in procs and d is not None},
                    unsure, changed, undetailed, programs)


def private_folder(own, me):
    """The run's own folder as a path may name it, as given and resolved (/tmp is /private/tmp
    on macOS), if it's given in full and plainly, and is this user's, no one else's to read or
    write: one shared, relative or someone else's owns nothing, and nor does one named through
    a link and back up, or a link with a slash after it (Codex's c4ee578d review, 2)."""
    if not own or not os.path.isabs(own) or os.path.normpath(own) != own:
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


def names(arg, folders):
    """Whether an argument is a path in one of `folders`, as given or resolved: a run's folder
    named through /tmp is in /private/tmp, which the folder's resolved form is."""
    return within(arg, folders) or (os.path.isabs(arg) and within(os.path.realpath(arg), folders))


class Job(NamedTuple):
    top: str
    start: float
    end: float
    group: object        # int, or None
    leader_start: object  # (seconds, microseconds), or None
    own: list
    me: int
    peers: frozenset = frozenset()  # the groups of other guarded jobs running now
    targets: tuple = ()  # where else the job's cargo builds: CARGO_TARGET_DIR, as it had it

    def built_here(self, exe):
        """Whether `exe` was built by this worktree's builds: in its target folders, each
        resolved, as a worktree's may be a link to another's (claude-desk's #107 verify), or
        where the job's cargo was told to build."""
        top = os.path.realpath(self.top)
        places = [os.path.realpath(os.path.join(top, t))
                  for t in ("target", os.path.join("desktop", "target"))]
        places += [os.path.realpath(t) for t in self.targets if t]
        return within(os.path.realpath(exe), places)


class Verdict(NamedTuple):
    proven: set      # pids proven the job's, built here or not
    tops: dict       # pid -> its tree, itself first: built here, proven the job's
    unsure: dict     # pid -> why it may be the job's but can't be told
    unowned: list    # pids built here, started during the job, that nothing ties to it
    unread: dict     # pid -> why: nothing of it could be read, and nothing ties it to the job


def tied(partial, proven, group, job):
    """Whether what was read of a process ties it to the job: in its group, under what's proven
    the job's, or in the run's own folder, or with its folder unread, which can't be told."""
    p = partial.proc
    return (group is not None and p.pgid == group) or p.ppid in proven \
        or partial.cwd is None or within(partial.cwd, job.own)


def judge(snap, job, known=frozenset()):
    """Which of what's running is proven the job's, from one snapshot and what an earlier look
    proved, `known`, as (pid, start): a process proven once stays so while it runs, though
    what proved it, as its parent, has ended since (claude-review of 99f7baec, 3)."""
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
        if (pid, p.start) in known:
            proven.add(pid)
            continue
        if group is not None and p.pgid == group:
            if not why_not and started(p) <= job.end:
                proven.add(pid)
                continue
            unsure[pid] = why_not or "it joined the job's group after the job ended"
        d = details.get(pid)
        # As the group's, only what started before the job ended (Codex's c4ee578d review, 3).
        if d is not None and started(p) <= job.end \
                and (within(d.cwd, job.own) or any(names(a, job.own) for a in d.argv)):
            proven.add(pid)
    children = {}
    for pid in during:
        children.setdefault(procs[pid].ppid, []).append(pid)
    queue = list(proven)
    while queue:
        parent = queue.pop()
        for child in children.get(parent, []):
            if child not in proven and procs[child].start > procs[parent].start:
                proven.add(child)
                queue.append(child)
    unsure = {pid: why for pid, why in unsure.items() if pid not in proven and candidate(pid)}
    # What may be the job's but couldn't be read, or changed while it was.
    unread = {}
    for pid, why in snap.unsure.items():
        # Its program read, not one built here, and nothing tying it to the job: another
        # agent's process caught starting or ending, as anyone's of this user is now and then,
        # which failed a job that passed. One tied to the job may have been caught as it
        # became one built here, so it's still looked at (claude-review of fb7c9285, 2). Its
        # program unread and its folder elsewhere, with nothing tying it to the job, it would
        # be no more than unowned read whole, which fails nothing (claude-harness' verify of
        # 129f0c39: another run's broker, its program removed as it ran).
        partial = snap.programs.get(pid)
        if partial is not None and (partial.exe is None or not job.built_here(partial.exe)) \
                and not tied(partial, proven, group, job):
            continue
        # Neither its program nor its folder read, but its arguments naming the run's own
        # folder: the job's, or can't be told (claude-desk's #107 verify).
        if partial is not None and partial.exe is None and partial.cwd is None:
            if any(names(a, job.own) for a in partial.argv or []):
                unsure.setdefault(pid, f"it couldn't be read, and it names the run's own folder: {why}")
                continue
            partial = None
        # Nothing of it read, neither its program nor its folder, but listed the same twice
        # outside the job's group, its parent nothing proven the job's: nothing ties it to the
        # job. Claude Code's own processes, started by an agent's session as two lint jobs ran,
        # were said as maybe each job's, and both failed (claude-surfaces, 2026-12-22). Said as
        # unread, which fails nothing.
        p = procs.get(pid)
        if partial is None and p is not None and pid not in proven \
                and (group is None or p.pgid != group) and p.ppid not in proven:
            unread[pid] = f"it couldn't be read: {why}"
            continue
        unsure.setdefault(pid, f"it couldn't be read: {why}")
    for pid, was in snap.changed.items():
        if was.uid == job.me and started(was) >= job.start \
                and ((group is not None and was.pgid == group) or was.ppid in proven):
            unsure.setdefault(pid, "it changed while it was read")
    for pid in snap.undetailed:
        p = procs[pid]
        if pid in proven or (group is not None and p.pgid == group) or p.ppid in proven:
            unsure.setdefault(pid, "its program couldn't be read")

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
    return Verdict(proven, tops, unsure, unowned, unread)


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


# How often what's running is looked at again while it has time to end by itself.
POLL = 0.25


def when(start):
    return time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(start[0])) if start else "?"


def checked_kill(pid, start):
    """`kill pid`, run only while pid is the process that started at `start`, as
    `TZ=UTC LC_ALL=C ps -o lstart=` says it, to the second, with the spaces ps pads it with."""
    began = time.strftime("%a %b %e %H:%M:%S %Y", time.gmtime(start[0]))
    return f"LC_ALL=C TZ=UTC ps -o lstart= -p {pid} | grep -qx '{began} *' && kill {pid}"


def peer_groups(state, own, system=None):
    """The process groups of the other guarded jobs running now, as each guard writes its
    job's beside its lock, in `state`: a lock whose guard has gone names nothing, and `own` is
    this job's. Whether a guard runs is read, never asked with a signal."""
    system = system or MacOS()
    groups = set()
    for name in sorted(os.listdir(state)) if os.path.isdir(state) else []:
        lock = os.path.join(state, name)
        if not (name == "lock" or name.startswith("lock.")) or os.path.realpath(lock) \
                == os.path.realpath(own):
            continue
        guard, group = bounded(os.path.join(lock, "pid"), 32), \
            bounded(os.path.join(lock, "group"), 32)
        try:
            guard, group = int(guard), int(group)
        except (TypeError, ValueError):
            continue
        try:
            if system.info(guard) is None:
                continue
        except Unsure:
            pass  # may run: what's its job's then gets no command, which is the careful way
        groups.add(group)
    return groups


def sweep(system, job, grace):
    """What the job left, as (what, pid, started, folder, said, command) for each: looked at
    until it has ended or for `grace` seconds, and never signalled."""
    until = time.time() + grace
    doubts, seen = {}, {}  # (pid, start) -> why; pid -> what a look read of it
    known = set()  # (pid, start) a look proved the job's
    while True:
        snap = snapshot(system, job.me, job.start)
        verdict = judge(snap, job, frozenset(known))
        known.update((pid, snap.procs[pid].start) for pid in verdict.proven)
        seen.update(snap.details)
        for pid, why in verdict.unsure.items():
            was = snap.procs.get(pid) or snap.changed.get(pid)
            doubts.setdefault((pid, was.start if was else None), why)
        if not (verdict.tops or verdict.unsure) or time.time() >= until:
            break
        time.sleep(POLL)
    # What an earlier look couldn't tell stays so while the same process runs: the group's
    # leader ending since doesn't make it the job's (Codex's c4ee578d review, 1).
    unsure = dict(verdict.unsure)
    for (pid, start), why in doubts.items():
        if start is not None and pid in snap.procs and snap.procs[pid].start == start:
            unsure.setdefault(pid, why)
    tops = {pid: tree for pid, tree in verdict.tops.items() if pid not in unsure}

    def said_of(pid):
        d = snap.details.get(pid) or seen.get(pid)
        if d is None:
            return "?", "?"
        return d.cwd or "?", " ".join(d.argv) or d.exe

    def started_of(pid):
        p = snap.procs.get(pid) or snap.changed.get(pid)
        return when(p.start if p else None)

    def ending(pids):
        # A command only for what the last look read the same twice: a number that changed
        # while read is another's, and one that couldn't be read may be anyone's (claude-review
        # of 99f7baec, 2). The rest are said, to be looked at before they're ended. Each
        # signal only while its number is the process that started when this look read: the
        # log is read, and the command run, maybe hours later (the guard recheck, N3).
        if all(p in snap.procs and p not in snap.changed for p in pids):
            return "; ".join(checked_kill(p, snap.procs[p].start) for p in pids)
        return None

    def peers(pid):
        # In another guarded job's group, or under one of its processes: its tests, still
        # running, and not this job's reader's to end (the guard recheck, N3).
        parent, seen = pid, set()
        while parent in snap.procs and parent not in seen:
            if snap.procs[parent].pgid in job.peers:
                return True
            seen.add(parent)
            parent = snap.procs[parent].ppid
        return False

    lines, listed = [], set()
    for top, tree in tops.items():
        cwd, said = said_of(top)
        try:
            running = held(snap.details[top].argv)
        except Exception as e:  # what it held is only words in the log
            running = f"what it held couldn't be read: {e!r}"
        if running:
            said += f" ({running})"
        if len(tree) > 1:
            said += " (running: " + "; ".join(said_of(p)[1] for p in tree[1:]) + ")"
        lines.append(("left", top, started_of(top), cwd, said, ending(tree)))
        listed.update(tree)
    for pid, why in sorted(unsure.items()):
        if pid not in listed:
            listed.add(pid)
            cwd, said = said_of(pid)
            lines.append(("unsure", pid, started_of(pid), cwd, f"{said} ({why})", ending([pid])))
    for pid, why in sorted(verdict.unread.items()):
        if pid not in listed:
            listed.add(pid)
            cwd, said = said_of(pid)
            lines.append(("unread", pid, started_of(pid), cwd, f"{said} ({why})", ending([pid])))
    for pid in verdict.unowned:
        if pid not in listed:
            listed.add(pid)
            cwd, said = said_of(pid)
            if peers(pid):
                lines.append(("peer", pid, started_of(pid), cwd, said, None))
            else:
                lines.append(("unowned", pid, started_of(pid), cwd, said, ending([pid])))
    return lines


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "own":
        # The run's own folder's places as the job starts, for the sweep at its end: one a job
        # takes away before it ends still names what it started (`--own-start`).
        print("\n".join(private_folder(sys.argv[2], os.getuid())))
        return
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
    # The run's own folder's places as `own` read them when the job started, a line each: a
    # folder taken away by the job's end still names what was started in it.
    a.add_argument("--own-start", default="")
    a.add_argument("--target-dir", default="")
    a.add_argument("--state", default="")
    a.add_argument("--lock", default="")
    args = a.parse_args()
    leader = None
    if args.leader_start:
        sec, _, usec = args.leader_start.partition(".")
        leader = (int(sec), int(usec or 0))
    # A look that never ends would hold the guard and its slot: a read stuck on a mount, say.
    # Past this it exits 1, which the guard takes as a look that couldn't be made.
    faulthandler.dump_traceback_later(args.grace + 120, exit=True)
    me = os.getuid()
    own = set(private_folder(args.own, me))
    own.update(p for p in args.own_start.splitlines() if os.path.isabs(p))
    job = Job(args.top, leader[0] + leader[1] / 1e6 if leader else args.start, args.end,
              int(args.group) if args.group else None, leader, sorted(own), me,
              frozenset(peer_groups(args.state, args.lock)) if args.state else frozenset(),
              (args.target_dir,) if args.target_dir else ())
    for what, pid, started_at, cwd, said, command in sweep(MacOS(), job, args.grace):
        print(f"{what}\t{pid}\t{started_at}\t{one_line(cwd)}\t{command or '-'}\t"
              f"{one_line(said)}")


if __name__ == "__main__":
    try:
        main()
    except Unlisted as e:
        print(f"reap.py: couldn't look for what was left running: {e}", file=sys.stderr)
        sys.exit(3)
