"""A profile's deps/ builds of a crate that a newer build of it replaced, for the guard's prune.

    prune_deps.py <profile>/deps <minutes>
    prune_deps.py <profile>/examples <minutes> --newest

Cargo on the Mac keeps every build of a unit in deps/, each file named for the unit's hash:
a test binary cellix-<hash> beside its .d, .dSYM and .rcgu.o files, a library's
lib<name>-<hash>.rlib and .rmeta beside <name>-<hash>.d. A rebuild writes a new hash and
leaves the last one's files. On 2026-12-21 a worktree held 38 such test binaries (2 GB),
all under a day old, which the guard's day rule never reached (claude-2).

A unit's files are one set, by its hash. A set nothing has read or written for <minutes> goes
when another set of the same crate name was read or written within them, the rule
harness/linux/prune.sh keeps for the Linux check's build/ folders, with reads counted too.
Cargo writes nothing to a build that's still fresh, so writes alone can't show it's in use.
Reads can: rustc reads a dependency's .rmeta for each crate built on it, and a test run reads
its binary. On 2026-12-21 a crossterm written at 03:30 and read at 16:10 was another build's,
with other features, still in use. A read that isn't a build's (a backup, say) only keeps a set
longer. A set with no newer sibling stays however old, or every dependency would be built again
after a prune. Only entries directly in deps/, never through a link, and never a link itself.
Prints how many entries it removed.

With --newest, as the guard prunes examples/ at every job (#140), a set nothing has used for
<minutes> goes when a set of the same name was used since it, however long ago: every tour built
the console example again, and one worktree kept 865 builds of it, 3.8 GB, on 2026-12-23.
"""
import os
import re
import shutil
import stat
import sys
import time

UNIT = re.compile(r"^(?P<stem>.+)-(?P<hash>[0-9a-f]{16})(?P<rest>\..*)?$")
LIBRARY = (".rlib", ".rmeta", ".dylib", ".a", ".so")


def crate(stem, rest):
    """The crate's name: a library's files carry lib before it, its .d and binaries don't."""
    if rest in LIBRARY and stem.startswith("lib"):
        return stem[3:]
    return stem


def sets(deps):
    """{hash: (name, last read or write, [entries])} of the units in deps."""
    found = {}
    with os.scandir(deps) as entries:
        for entry in entries:
            m = UNIT.match(entry.name)
            if not m:
                continue
            info = entry.stat(follow_symlinks=False)
            if stat.S_ISLNK(info.st_mode):
                continue
            name = crate(m["stem"], m["rest"] or "")
            unit = found.setdefault(m["hash"], [set(), 0.0, []])
            unit[0].add(name)
            unit[1] = max(unit[1], info.st_mtime, info.st_atime)
            unit[2].append(entry.path)
    # A hash whose files disagree on the crate's name is left alone.
    return {h: (names.pop(), newest, paths)
            for h, (names, newest, paths) in found.items() if len(names) == 1}


def prune(deps, minutes, newest_only=False):
    try:
        info = os.lstat(deps)
    except OSError:
        return 0
    if not stat.S_ISDIR(info.st_mode):
        return 0
    since = time.time() - minutes * 60
    by_crate = {}
    for name, newest, paths in sets(deps).values():
        by_crate.setdefault(name, []).append((newest, paths))
    removed = 0
    for units in by_crate.values():
        latest = max(newest for newest, _ in units)
        if not newest_only and latest < since:
            continue
        for newest, paths in units:
            if newest >= since or newest >= latest:
                continue
            for path in paths:
                try:
                    if stat.S_ISDIR(os.lstat(path).st_mode):
                        shutil.rmtree(path)
                    else:
                        os.unlink(path)
                    removed += 1
                except OSError:
                    pass
    return removed


if __name__ == "__main__":
    print(prune(sys.argv[1], int(sys.argv[2]), "--newest" in sys.argv[3:]))
