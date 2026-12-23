"""Other worktrees' whole targets, for the guard while the disk is under its mark (#140).

    prune_targets.py --state STATE --own TOP --need-bytes N [--idle-minutes M]

One target per worktree cost 120 GB in an evening on 2026-12-23, and sccache gives back only the
third-party builds in one (about 3 GB of 22): the rest, the workspace's incremental and linked
builds, only its own target holds, and a worktree that comes back rebuilds it in about 400 s of
CPU with the cache warm. So a target left alone goes whole, the oldest first, until N bytes are
free, and only where all of these hold:

- it is Cargo's: a folder `target` with Cargo's CACHEDIR.TAG, not a link, directly in a
  worktree of this repository that `git worktree list` names;
- that worktree is neither the main checkout nor TOP, the job's own;
- nothing in it was written for M minutes (180), as far as two levels down;
- no process runs from it, nor has its folder inside it, and no cargo, rustc or the like runs
  with its folder in the worktree;
- no guarded job runs in that worktree (a slot in STATE whose guard runs names it) or waits
  for a slot there (a live ticket in STATE/queue whose guard's folder is in it).

What runs is read with ps and lsof. Where either fails, or doesn't list this process itself, it is
unknown, and nothing goes (claude-1's review): no process found isn't no process running.

A target goes by renaming it first, so a build starting meanwhile makes a new one rather than
finding half of the old. Prints one line for each removed: its path, its size and how long it
was left alone.
"""
import argparse
import os
import re
import shutil
import stat
import subprocess
import time

TAG = b"Signature: 8a477f597d28d172789f06886806bc55"
BUILDERS = {"cargo", "rustc", "clippy-driver", "rust-analyzer", "cargo-nextest", "sccache",
            "rustdoc"}


def worktrees(own):
    out = subprocess.run(["git", "-C", own, "worktree", "list", "--porcelain"],
                         capture_output=True, text=True, check=True).stdout
    paths = [line[len("worktree "):] for line in out.splitlines() if line.startswith("worktree ")]
    # The first is the main checkout.
    return paths[0] if paths else None, paths[1:]


def inside(path, folder):
    return path == folder or path.startswith(folder.rstrip("/") + "/")


def newest(target):
    """The latest write in the target, two levels down: a profile, and its deps or incremental."""
    latest = os.lstat(target).st_mtime
    for level1 in os.scandir(target):
        try:
            latest = max(latest, level1.stat(follow_symlinks=False).st_mtime)
            if level1.is_dir(follow_symlinks=False):
                for level2 in os.scandir(level1.path):
                    latest = max(latest, level2.stat(follow_symlinks=False).st_mtime)
        except OSError:
            pass
    return latest


def size(target):
    total = 0
    seen = set()
    for root, dirs, files in os.walk(target):
        for name in files + dirs:
            try:
                info = os.lstat(os.path.join(root, name))
            except OSError:
                continue
            if (info.st_dev, info.st_ino) in seen:
                continue
            seen.add((info.st_dev, info.st_ino))
            total += info.st_blocks * 512
    return total


class Unknown(Exception):
    """What runs couldn't be read."""


def read(command, **kw):
    try:
        out = subprocess.run(command, capture_output=True, text=True, timeout=60, **kw)
    except (OSError, subprocess.SubprocessError) as e:
        raise Unknown(f"{command[0]}: {e}")
    if out.returncode:
        raise Unknown(f"{command[0]} exited {out.returncode}")
    return out.stdout


def processes():
    """[(pid, folder or None, args)] of every process this user can read."""
    rows = {}
    for line in read(["ps", "-A", "-o", "pid=,args="]).splitlines():
        pid, _, args = line.strip().partition(" ")
        if pid.isdigit():
            rows[int(pid)] = [None, args]
    me = os.getpid()
    if me not in rows:
        raise Unknown("ps didn't list this process")
    pid = None
    for line in read(["lsof", "-n", "-P", "-d", "cwd", "-Fpn"]).splitlines():
        if line.startswith("p") and line[1:].isdigit():
            pid = int(line[1:])
        elif line.startswith("n") and pid in rows:
            rows[pid][0] = os.path.realpath(line[1:])
    if rows[me][0] is None:
        raise Unknown("lsof didn't give this process's folder")
    return [(p, cwd, args) for p, (cwd, args) in rows.items()]


def started(pid):
    # The guard waiting is running: ps failing for it is unknown, not gone.
    return read(["ps", "-o", "lstart=", "-p", str(pid)],
                env={**os.environ, "TZ": "UTC", "LC_ALL": "C"})


def busy_trees(state, procs):
    """The worktrees a guarded job runs in now, or waits to."""
    folders = {pid: cwd for pid, cwd, _ in procs}
    busy = set()
    for name in os.listdir(state) if os.path.isdir(state) else []:
        if name != "lock" and not name.startswith("lock."):
            continue
        try:
            pid = int(open(os.path.join(state, name, "pid")).read().strip())
            top = open(os.path.join(state, name, "top")).read().strip()
        except (OSError, ValueError):
            continue
        if pid in folders:
            busy.add(os.path.realpath(top))
    queue = os.path.join(state, "queue")
    for name in os.listdir(queue) if os.path.isdir(queue) else []:
        m = re.search(r"-(\d+)$", name)
        if not m or name.startswith("."):
            continue
        pid = int(m.group(1))
        try:
            held = open(os.path.join(queue, name)).read()
        except OSError:
            continue
        # A ticket whose guard has gone, or whose number is another process's now, waits for
        # nothing; an older guard's empty ticket counts while its pid runs.
        if pid in folders and (not held or started(pid) == held) and folders[pid]:
            busy.add(folders[pid])
    return busy


def in_use(tree, target, procs):
    for _, cwd, args in procs:
        first = args.split(" ", 1)[0]
        if target in args or (cwd and inside(cwd, target)):
            return True
        if cwd and inside(cwd, tree) and (first.startswith("target/")
                                          or os.path.basename(first) in BUILDERS):
            return True
    return False


def candidates(state, own, idle_minutes):
    main, trees = worktrees(own)
    procs = processes()
    busy = busy_trees(state, procs)
    since = time.time() - idle_minutes * 60
    found = []
    for tree in trees:
        tree = os.path.realpath(tree)
        if main and tree == os.path.realpath(main) or tree == os.path.realpath(own):
            continue
        target = os.path.join(tree, "target")
        try:
            info = os.lstat(target)
            if not stat.S_ISDIR(info.st_mode):
                continue
            with open(os.path.join(target, "CACHEDIR.TAG"), "rb") as f:
                if not f.read(len(TAG)) == TAG:
                    continue
            last = newest(target)
        except OSError:
            continue
        if last >= since or any(inside(b, tree) or inside(tree, b) for b in busy):
            continue
        if in_use(tree, target, procs):
            continue
        found.append((last, tree, target))
    return sorted(found)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--state", required=True)
    a.add_argument("--own", required=True)
    a.add_argument("--need-bytes", type=int, required=True)
    a.add_argument("--idle-minutes", type=int, default=180)
    args = a.parse_args()
    freed = 0
    try:
        found = candidates(args.state, args.own, args.idle_minutes)
    except Unknown as e:
        print(f"nothing removed: what runs couldn't be read ({e})", flush=True)
        return
    for last, tree, target in found:
        if freed >= args.need_bytes:
            break
        took = size(target)
        aside = os.path.join(tree, f".target-pruning-{os.getpid()}")
        try:
            os.rename(target, aside)
        except OSError:
            continue
        shutil.rmtree(aside, ignore_errors=True)
        freed += took
        print(f"removed {target}: {took >> 20} MB, left alone {int((time.time() - last) // 3600)} h",
              flush=True)


if __name__ == "__main__":
    main()
