"""What a scene or a perf case started, ended before its cache goes.

Sessions outlive Cellix by design: their hosts run on, apart, under launchd. A scene's hosts
are ended by the cache folder they serve, so a cache removed before they were ended leaves them
running with nothing that names them but their command line: twenty of the tour's layout and
Find scenes stayed alive for days that way, and a perf run stopped for its time left its server
and hosts, as Python's default TERM ends a process without running its `finally` (#166).
"""
import atexit
import os
import signal
import subprocess
import sys


def end_hosts(cache):
    """Ends every process whose command line names `cache`, as given or resolved: a host's
    socket path is the one it was given, and /tmp is /private/tmp on macOS."""
    for name in {cache, os.path.realpath(cache)}:
        subprocess.run(["pkill", "-9", "-f", name], stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL)


class Caches:
    """The caches a run's scenes were given. One whose folder has gone has its hosts ended at
    the next look, and every one still kept is ended as the run ends, however it ends."""

    def __init__(self):
        self.kept = []
        atexit.register(self.end_all)

    def track(self, cache):
        if cache and cache not in self.kept:
            self.kept.append(cache)

    def end_gone(self):
        for cache in [c for c in self.kept if not os.path.isdir(c)]:
            end_hosts(cache)
            self.kept.remove(cache)

    def end_all(self):
        for cache in self.kept:
            end_hosts(cache)
        self.kept = []


def stop_on_term():
    """A TERM, as the guard sends a job it stops, ends the script as an exception does, so its
    `finally` blocks and `atexit` run and end what it started."""
    def stop(signum, _frame):
        signal.signal(signum, signal.SIG_DFL)
        sys.exit(128 + signum)
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGHUP, stop)
