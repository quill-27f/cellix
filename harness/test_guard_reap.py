"""The guard ends what a job left running from programs built in its worktree, logs each, and
fails a job that passed but left one; it leaves alone what ended by itself in time and what was
running before the job began."""
import os
import platform
import shutil
import signal
import subprocess
import tempfile
import time
import unittest

GUARD = os.path.join(os.path.dirname(os.path.abspath(__file__)), "guard.sh")


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


@unittest.skipUnless(platform.system() == "Darwin" and not os.environ.get("CI"),
                     "the guard runs jobs as they are elsewhere")
class Reap(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory(dir="/tmp")
        self.repo = os.path.realpath(self.dir.name)
        subprocess.run(["git", "init", "-q", self.repo], check=True)
        built = os.path.join(self.repo, "target", "debug")
        os.makedirs(built)
        # A program built here, which runs as itself and not as a shell. Built, as a copy of
        # /bin/sleep is a system program macOS ends when it runs from elsewhere.
        self.program = os.path.join(built, "leftover")
        source = os.path.join(self.repo, "leftover.c")
        with open(source, "w") as f:
            # With a second argument it starts /bin/sleep under it, as a host runs an agent.
            f.write("#include <stdlib.h>\n#include <unistd.h>\n"
                    "int main(int c, char **v) {\n"
                    "  if (c > 2 && fork() == 0) execl(\"/bin/sleep\", \"sleep\", v[2], (char *)0);\n"
                    "  sleep(atoi(v[1])); return 0; }\n")
        subprocess.run(["cc", "-o", self.program, source], check=True)
        self.log = os.path.join(self.repo, ".git", "cellix-guard", "guard.log")
        self.pids = os.path.join(self.repo, "pids")

    def tearDown(self):
        for pid in self.started():
            if alive(pid):
                os.kill(pid, signal.SIGKILL)
        self.dir.cleanup()

    def started(self):
        if not os.path.exists(self.pids):
            return []
        with open(self.pids) as f:
            return [int(p) for p in f.read().split()]

    def guard(self, script, grace="3"):
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": grace, "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env.pop("CI", None)
        # Started apart, as a server is: the job's own shell is long gone when it's looked for.
        job = f"( {script} > /dev/null 2>&1 & echo $! >> {self.pids} ); exit 0"
        return subprocess.run([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                              cwd=self.repo, capture_output=True, text=True, env=env,
                              timeout=300)

    def logged(self):
        if not os.path.exists(self.log):
            return ""
        with open(self.log) as f:
            return f.read()

    def test_a_leftover_built_here_is_ended_logged_and_fails_the_job(self):
        ran = self.guard(f"{self.program} 120")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        [pid] = self.started()
        self.assertFalse(alive(pid))
        self.assertIn(f"left running, ended: pid {pid}", self.logged())
        self.assertIn("leftover 120", self.logged())

    def test_what_runs_under_a_leftover_is_named_and_ended_with_it(self):
        # A child of this run's own, as pgrep looks machine-wide.
        child = f"121.{os.getpid()}"
        ran = self.guard(f"{self.program} 120 {child}")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        self.assertIn(f"(running: sleep {child})", self.logged())
        # The reaper's last signal is a kill it doesn't wait on, which a loaded machine takes a
        # moment over: two verifies at once each found the child still listed just after.
        until = time.time() + 10
        while True:
            out = subprocess.run(["pgrep", "-f", f"^sleep {child}$"], capture_output=True,
                                 text=True)
            if not out.stdout.strip() or time.time() > until:
                break
            time.sleep(0.1)
        self.assertEqual(out.stdout.strip(), "", "the child outlived its parent")

    def test_one_run_through_a_link_elsewhere_is_found(self):
        elsewhere = tempfile.mkdtemp(dir="/tmp")
        try:
            link = os.path.join(elsewhere, "program")
            os.symlink(self.program, link)
            ran = self.guard(f"{link} 120")
            self.assertEqual(ran.returncode, 70, ran.stderr)
            [pid] = self.started()
            self.assertFalse(alive(pid))
        finally:
            shutil.rmtree(elsewhere)

    def test_one_that_ends_by_itself_in_time_passes(self):
        ran = self.guard(f"{self.program} 1", grace="5")
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertNotIn("left running", self.logged())

    def test_what_ran_before_the_job_is_left_alone(self):
        before = subprocess.Popen([self.program, "120"])
        try:
            time.sleep(3)
            ran = self.guard("true")
            self.assertEqual(ran.returncode, 0, ran.stderr)
            self.assertTrue(alive(before.pid))
        finally:
            before.kill()
            before.wait()


if __name__ == "__main__":
    unittest.main()
