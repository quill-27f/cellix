"""What a scene or a perf case started is ended before its cache goes (#166)."""
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import leftovers  # noqa: E402


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    # A zombie of ours counts as gone.
    done, _ = os.waitpid(pid, os.WNOHANG)
    return done == 0


def gone_within(pid, seconds=5):
    until = time.time() + seconds
    while time.time() < until:
        if not alive(pid):
            return True
        time.sleep(0.05)
    return False


class Hosts(unittest.TestCase):
    def a_host_of(self, cache):
        """A stand-in session host: a process whose command line names a socket in `cache`."""
        socket = os.path.join(cache, "cellix", "sessions", "0123456789abcdef", "1-2.sock")
        host = subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(60)",
                                 socket])
        self.addCleanup(lambda: host.poll() is None and host.kill())
        return host

    def test_a_given_cache_has_its_hosts_ended_once_its_folder_has_gone(self):
        # The tour's layout scenes gave a TemporaryDirectory of their own: it went, and their
        # shells' hosts ran on.
        caches = leftovers.Caches()
        cache = tempfile.mkdtemp(prefix="cx", dir="/tmp")
        host = self.a_host_of(cache)
        caches.track(cache)
        caches.end_gone()
        self.assertTrue(alive(host.pid), "a cache still kept lost its hosts")
        shutil.rmtree(cache)
        caches.end_gone()
        self.assertTrue(gone_within(host.pid), "a host of a cache that went was left")
        self.assertEqual(caches.kept, [])

    def test_a_host_named_by_the_resolved_path_is_ended_too(self):
        # /tmp is /private/tmp on macOS: a host given the one isn't found by the other.
        cache = tempfile.mkdtemp(prefix="cx", dir="/tmp")
        self.addCleanup(shutil.rmtree, cache, True)
        host = self.a_host_of(os.path.realpath(cache))
        leftovers.end_hosts(cache)
        self.assertTrue(gone_within(host.pid))

    def test_every_cache_still_kept_is_ended_as_the_run_ends(self):
        cache = tempfile.mkdtemp(prefix="cx", dir="/tmp")
        self.addCleanup(shutil.rmtree, cache, True)
        host = self.a_host_of(cache)
        caches = leftovers.Caches()
        caches.track(cache)
        caches.end_all()
        self.assertTrue(gone_within(host.pid))


class Term(unittest.TestCase):
    def test_a_term_runs_the_scripts_cleanup(self):
        # perf.py, stopped by the guard, never ran its finally: its server and hosts stayed.
        folder = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, folder, True)
        cleaned = os.path.join(folder, "cleaned")
        ready = os.path.join(folder, "ready")
        script = (f"import sys, time; sys.path.insert(0, {HERE!r}); import leftovers\n"
                  "leftovers.stop_on_term()\n"
                  "try:\n"
                  f"    open({ready!r}, 'w').close()\n"
                  "    time.sleep(60)\n"
                  "finally:\n"
                  f"    open({cleaned!r}, 'w').close()\n")
        run = subprocess.Popen([sys.executable, "-I", "-c", script])
        self.addCleanup(lambda: run.poll() is None and run.kill())
        until = time.time() + 10
        while not os.path.exists(ready) and time.time() < until:
            time.sleep(0.05)
        run.send_signal(signal.SIGTERM)
        self.assertEqual(run.wait(10), 128 + signal.SIGTERM)
        self.assertTrue(os.path.exists(cleaned), "a TERM skipped the script's cleanup")


if __name__ == "__main__":
    unittest.main()
