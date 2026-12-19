"""Ends what a guarded job left running (guard.sh).

    python3 -I harness/reap.py TOP START GRACE [GROUP [OWN]]

What counts: a process of this user, started at or after START (seconds since 1970), whose
program is one built in the worktree at TOP (under target/ or desktop/target/), run from there
or through a link elsewhere, as tests link it into their own folders. A test's server outlived
its folder that way for hours, twenty-five at once, each looking at git in a folder that wasn't
there.

Only what is the job's is ended: a process in the job's process group GROUP, or one whose
command or folder is in OWN, the folder the run made for itself (harness/x's), as a host
started apart from the job is, in a session or a launchd job of its own. One built here that
neither ties to the job, as a program a person started by hand from the worktree, or a peer
job's, is said and left alone. macOS keeps other processes' environments to themselves, so a
mark set in the job's environment can't be read back.

Each is given GRACE seconds to end by itself, as a server whose folder was removed does, then
asked to end and made to, with what runs under it. A process is signalled only while it's still
the one found, by its start time and command: a number given to another since is left alone.

Prints a line for each: `ended`, `changed` (its number is another process's now: not
signalled) or `unowned` (not the job's: not signalled), then its pid, the folder it ran in and
its command.
"""
import json
import os
import signal
import stat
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


class Unlisted(Exception):
    """`ps` couldn't list processes: what's running is unknown, not nothing."""


# How long ps or lsof may take: a sweep that waits on one forever never ends what it found.
ASKING = 30
C = {**os.environ, "LC_ALL": "C"}


def listing(*columns):
    """Every process, with `columns`, as `ps` lists them; Unlisted if it couldn't."""
    try:
        ran = subprocess.run(["ps", "-A", "-ww", "-o", ",".join(columns)], capture_output=True,
                             text=True, errors="replace", env=C, timeout=ASKING)
    except subprocess.TimeoutExpired:
        raise Unlisted(f"ps didn't answer in {ASKING} s") from None
    if ran.returncode != 0:
        raise Unlisted(f"ps exited {ran.returncode}: {ran.stderr.strip()}")
    return ran.stdout


def lsof(pid, kind):
    """The path `lsof` gives for pid's `txt` (its program) or `cwd`, or "" if it gave none."""
    try:
        out = subprocess.run(["lsof", "-a", "-p", str(pid), "-d", kind, "-Fn"],
                             capture_output=True, text=True, errors="replace",
                             timeout=ASKING).stdout
    except subprocess.TimeoutExpired:
        return ""
    for line in out.splitlines():
        if line.startswith("n"):
            return line[1:]
    return ""


UNKNOWN = ("?", "?")


def identity(pid):
    """What says pid is the process found and not another given its number since: when it
    started, to the second, and its command. None once it's gone; UNKNOWN if ps didn't say."""
    try:
        ran = subprocess.run(["ps", "-ww", "-o", "lstart=,command=", "-p", str(pid)],
                             capture_output=True, text=True, errors="replace", env=C,
                             timeout=ASKING)
    except subprocess.TimeoutExpired:
        return UNKNOWN
    fields = ran.stdout.strip().split(None, 5)
    if ran.returncode != 0 or not fields:
        return None
    if len(fields) < 5:
        return UNKNOWN
    return (" ".join(fields[:5]), fields[5].rstrip() if len(fields) > 5 else "")


def built_here(program, pid, places):
    # A link resolves to what it points at, as a test's link into its own folder does.
    if os.path.isabs(program) and os.path.exists(program):
        path = os.path.realpath(program)
    else:
        # Run through a name `ps` doesn't resolve, or from a file since removed: asked of
        # lsof only then, as every process started during a long job is looked at.
        path = os.path.realpath(lsof(pid, "txt") or "/")
    return any(path.startswith(p) for p in places)


def owned_places(own):
    """The run's own folder as a command or folder may name it: as given and resolved (/tmp is
    /private/tmp on macOS). None given, or one that isn't a folder, owns nothing."""
    if not own or not os.path.isdir(own) or os.path.realpath(own) == "/":
        return []
    return sorted({os.path.join(own.rstrip(os.sep), ""),
                   os.path.join(os.path.realpath(own), "")})


def leftovers(top, start, spare, group=None, own=""):
    """What the job left: {pid: identity} of those that are the job's, and (pid, folder,
    command) of those built here and started during it that nothing ties to it."""
    places = [os.path.join(os.path.realpath(top), t) + os.sep
              for t in ("target", os.path.join("desktop", "target"))]
    ours = owned_places(own)
    now = time.time()
    out = listing("pid=", "pgid=", "uid=", "etime=", "comm=")
    found, unowned = {}, []
    for line in out.splitlines():
        fields = line.split(None, 4)
        if len(fields) < 5:
            continue
        pid, pgid, uid, etime, program = (int(fields[0]), int(fields[1]), int(fields[2]),
                                          fields[3], fields[4])
        if uid != os.getuid() or pid in spare:
            continue
        # Started before the job: not the job's.
        if now - seconds(etime) < start - 1:
            continue
        if not built_here(program, pid, places):
            continue
        found_as = identity(pid)
        if found_as is None or found_as == UNKNOWN:
            continue
        command = found_as[1]
        cwd = lsof(pid, "cwd")
        if (group is not None and pgid == group) \
                or any(p in command or (cwd + os.sep).startswith(p) for p in ours):
            found[pid] = found_as
        else:
            unowned.append((pid, cwd or "?", command or "?"))
    return found, unowned


def descendants(pid):
    """pid's children, theirs and on, each as (pid, identity)."""
    out = listing("pid=", "ppid=", "lstart=", "command=")
    children = {}
    for line in out.splitlines():
        fields = line.split(None, 7)
        if len(fields) >= 7:
            children.setdefault(int(fields[1]), []).append(
                (int(fields[0]), (" ".join(fields[2:7]), fields[7].rstrip() if len(fields) > 7 else "")))
    found, queue = [], [pid]
    while queue:
        for child in children.get(queue.pop(), []):
            found.append(child)
            queue.append(child[0])
    return found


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


def held(command):
    """What a Cellix session host was running, from the job beside its socket, and the test
    that started it: what names the test that left it."""
    words = command.split()
    if "session-host" not in words or words.index("session-host") + 1 >= len(words):
        return ""
    socket = words[words.index("session-host") + 1]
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


def end(tree, kill=os.kill, identity=identity, wait=2):
    """Asks each of `tree`, (pid, identity) pairs, to end, then makes those that haven't,
    signalling a number only while it's still the process found: rechecked before TERM and
    again before KILL. Returns the pids that were another process's when they'd have been
    signalled (or couldn't be told apart), which weren't."""
    changed = set()

    def still(pid, found_as):
        now = identity(pid)
        if now is not None and now != found_as:
            changed.add(pid)
        return now == found_as

    asked = []
    for pid, found_as in tree:
        if still(pid, found_as):
            try:
                kill(pid, signal.SIGTERM)
                asked.append((pid, found_as))
            except ProcessLookupError:
                pass
    until = time.time() + wait
    running = asked
    while running and time.time() < until:
        time.sleep(0.1)
        running = [(p, f) for p, f in running if identity(p) == f]
    for pid, found_as in running:
        if still(pid, found_as):
            try:
                kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
    return changed


def main():
    top, start, grace = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
    group = int(sys.argv[4]) if len(sys.argv) > 4 and sys.argv[4] else None
    own = sys.argv[5] if len(sys.argv) > 5 else ""
    spare = {os.getpid(), os.getppid()}
    left, unowned = leftovers(top, start, spare, group, own)
    until = time.time() + grace
    while left and time.time() < until:
        time.sleep(0.25)
        left = {p: f for p, f in left.items() if identity(p) == f}
    ended, tree = [], []
    for pid, found_as in left.items():
        command = found_as[1]
        # What runs under it is the job's too, as it started it, and goes with it: an agent
        # under a host would outlive the host.
        under = descendants(pid)
        said = command or "?"
        try:
            running = held(command)
        except Exception as e:  # what it held is only words in the log: it's ended all the same
            running = f"what it held couldn't be read: {e!r}"
        if running:
            said += f" ({running})"
        if under:
            said += " (running: " + "; ".join(f[1] for _, f in under) + ")"
        ended.append((pid, lsof(pid, "cwd") or "?", said))
        tree += [(pid, found_as)] + under
    changed = end(tree)
    for pid, cwd, command in ended:
        what = "changed" if pid in changed else "ended"
        print(f"{what}\t{pid}\t{one_line(cwd)}\t{one_line(command)}")
    for pid, cwd, command in unowned:
        print(f"unowned\t{pid}\t{one_line(cwd)}\t{one_line(command)}")


def one_line(text):
    """A log record's field: on one line, with no tab to split it."""
    return "".join(" " if c < " " or c == "\x7f" else c for c in text)


if __name__ == "__main__":
    try:
        main()
    except Unlisted as e:
        print(f"reap.py: couldn't look for what was left running: {e}", file=sys.stderr)
        sys.exit(3)
