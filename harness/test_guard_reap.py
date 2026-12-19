"""The guard ends what a job left running from programs built in its worktree, logs each, and
fails a job that passed but left one; it leaves alone what ended by itself in time and what was
running before the job began."""
import json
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

    def guard(self, script, grace="3", timeout=300, path=None, own=None):
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": grace, "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env.pop("CELLIX_GUARD_OWN", None)
        if own:
            env["CELLIX_GUARD_OWN"] = own
        if path:
            env["PATH"] = f"{path}:{env['PATH']}"
        env.pop("CI", None)
        # Started apart, as a server is: the job's own shell is long gone when it's looked for.
        job = f"( {script} > /dev/null 2>&1 & echo $! >> {self.pids} ); exit 0"
        return subprocess.run([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                              cwd=self.repo, capture_output=True, text=True, env=env,
                              timeout=timeout)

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
        ran = self.guard(f"{self.program} 120 121")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        self.assertIn("(running: sleep 121)", self.logged())
        out = subprocess.run(["pgrep", "-f", "^sleep 121$"], capture_output=True, text=True)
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

    def test_a_host_left_running_names_the_test_that_started_it(self):
        # Desktop's tests left a Cellix host running twice, named only by the shell it held in
        # a folder since removed (18 December 2026): the host keeps the test's name beside its
        # socket, from CELLIX_TEST_NAME, and the log line says it.
        source = os.path.join(self.repo, "host.c")
        with open(source, "w") as f:
            f.write("#include <unistd.h>\nint main(void) { sleep(120); return 0; }\n")
        host = os.path.join(self.repo, "target", "debug", "cellix")
        subprocess.run(["cc", "-o", host, source], check=True)
        folder = os.path.join(self.repo, "sessions")
        os.makedirs(folder)
        socket = os.path.join(folder, "1-2.sock")
        with open(os.path.join(folder, "1-2.json"), "w") as f:
            json.dump({"argv": ["/bin/zsh"], "folder": "/tmp/.tmpAbc"}, f)
        with open(os.path.join(folder, "1-2.test"), "w") as f:
            f.write("tests::a_leaky_one\n")
        ran = self.guard(f"{host} session-host {socket}")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        self.assertIn("(holding: /bin/zsh in /tmp/.tmpAbc, started by test tests::a_leaky_one)",
                      self.logged())

    def fake_host(self):
        source = os.path.join(self.repo, "host.c")
        with open(source, "w") as f:
            f.write("#include <unistd.h>\nint main(void) { sleep(120); return 0; }\n")
        host = os.path.join(self.repo, "target", "debug", "cellix")
        subprocess.run(["cc", "-o", host, source], check=True)
        return host

    def test_a_host_whose_test_cache_went_is_still_named(self):
        # A Desktop test's own cache goes with the test, and everything beside the socket with
        # it: the test's name kept beside that folder, in the run's cache, still names it.
        host = self.fake_host()
        run = os.path.join(self.repo, "run")
        os.makedirs(run)
        cache = os.path.join(run, ".cacheAb12Cd")
        socket = os.path.join(cache, "cellix", "sessions", "ed57f2053e43c550", "1-2.sock")
        with open(cache + ".test", "w") as f:
            f.write("terminal::a_leaky_one::workspace\nand a second line")
        # Another whose cache left no name: nothing else is taken for one, not a file of the
        # same kind further up.
        unnamed = os.path.join(run, ".cacheEf34Gh", "cellix", "sessions", "ed57", "3-2.sock")
        with open(run + ".test", "w") as f:
            f.write("a decoy")
        ran = self.guard(f"{host} session-host {socket} & {host} session-host {unnamed}")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        logged = self.logged()
        self.assertIn(f"session-host {socket} (started by test terminal::a_leaky_one::workspace)\n",
                      logged)
        self.assertIn(f"session-host {unnamed}\n", logged)
        self.assertNotIn("decoy", logged)
        self.assertNotIn("second line", logged)

    def test_a_name_that_isnt_a_file_stops_nothing(self):
        # A pipe where a name would be is passed by: opening it to read would wait forever,
        # before anything left running was ended.
        host = self.fake_host()
        folder = os.path.join(self.repo, "sessions")
        os.makedirs(folder)
        sockets = [os.path.join(folder, f"{n}-2.sock") for n in (1, 3)]
        os.mkfifo(os.path.join(folder, "1-2.test"))
        ran = self.guard(f"{host} session-host {sockets[0]} & {host} session-host {sockets[1]}",
                         timeout=90)
        self.assertEqual(ran.returncode, 70, ran.stderr)
        for socket in sockets:
            self.assertIn(f"session-host {socket}\n", self.logged())
        out = subprocess.run(["pgrep", "-f", f"^{host} session-host"], capture_output=True,
                             text=True)
        self.assertEqual(out.stdout.strip(), "", "a leftover outlived the sweep")

    def test_a_listing_that_failed_is_not_taken_for_nothing_left(self):
        # ps answering the guard but not the reaper's listing: what's running is unknown, which
        # fails the job and says so, never as a count of what was ended.
        stand_in = os.path.join(self.repo, "bin")
        os.makedirs(stand_in)
        with open(os.path.join(stand_in, "ps"), "w") as f:
            f.write('#!/bin/sh\ncase "$*" in *uid=*) exit 1 ;; esac\nexec /bin/ps "$@"\n')
        os.chmod(os.path.join(stand_in, "ps"), 0o755)
        ran = self.guard("true", path=stand_in)
        self.assertEqual(ran.returncode, 70, ran.stderr)
        self.assertIn("reaper failed (exit 3)", self.logged())
        self.assertIn("couldn't be looked for", ran.stderr)
        self.assertNotIn("left 1 program", ran.stderr)

    def test_a_name_that_isnt_text_stops_nothing(self):
        # The name is the bytes a host was given; one that isn't UTF-8 is said as best it can
        # be, and every other leftover is still ended and logged.
        host = self.fake_host()
        folder = os.path.join(self.repo, "sessions")
        os.makedirs(folder)
        sockets = [os.path.join(folder, f"{n}-2.sock") for n in (1, 3)]
        with open(os.path.join(folder, "1-2.json"), "w") as f:
            json.dump({"argv": ["/bin/zsh"], "folder": "/tmp/.tmpAbc"}, f)
        with open(os.path.join(folder, "1-2.test"), "wb") as f:
            f.write(b"tests::bad\xffname")
        with open(os.path.join(folder, "3-2.json"), "wb") as f:
            f.write(b"\xff not json")
        ran = self.guard(f"{host} session-host {sockets[0]} & {host} session-host {sockets[1]}")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        logged = self.logged()
        self.assertIn(f"session-host {sockets[0]} (holding: /bin/zsh in /tmp/.tmpAbc, "
                      "started by test tests::bad\ufffdname)", logged)
        self.assertIn(f"session-host {sockets[1]}", logged)
        out = subprocess.run(["pgrep", "-f", f"^{host} session-host"], capture_output=True,
                             text=True)
        self.assertEqual(out.stdout.strip(), "", "a leftover outlived the sweep")

    def test_a_pipe_where_the_job_description_would_be_stops_nothing(self):
        # The job beside a host's socket is read without waiting and only so far: a pipe there
        # held the sweep up before anything was ended (Codex's batch 7 review, 3).
        host = self.fake_host()
        folder = os.path.join(self.repo, "sessions")
        os.makedirs(folder)
        sockets = [os.path.join(folder, f"{n}-2.sock") for n in (1, 3)]
        os.mkfifo(os.path.join(folder, "1-2.json"))
        with open(os.path.join(folder, "1-2.test"), "w") as f:
            f.write("tests::behind_a_pipe\n")
        with open(os.path.join(folder, "3-2.json"), "w") as f:
            f.write('{"argv": ["/bin/zsh"], "folder": "' + "x" * 2_000_000 + '"}')
        ran = self.guard(f"{host} session-host {sockets[0]} & {host} session-host {sockets[1]}",
                         timeout=90)
        self.assertEqual(ran.returncode, 70, ran.stderr)
        logged = self.logged()
        self.assertIn(f"session-host {sockets[0]} (started by test tests::behind_a_pipe)\n", logged)
        self.assertIn(f"session-host {sockets[1]}\n", logged)
        out = subprocess.run(["pgrep", "-f", f"^{host} session-host"], capture_output=True,
                             text=True)
        self.assertEqual(out.stdout.strip(), "", "a leftover outlived the sweep")

    def test_a_program_started_apart_during_the_job_is_left_alone_and_said(self):
        # Started by hand from this worktree while a job ran, as a person's own Cellix or a peer
        # job is: built here and started after the job, but not the job's, so not ended
        # (Codex's batch 7 review, 2).
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": "1", "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env.pop("CI", None)
        env.pop("CELLIX_GUARD_OWN", None)
        job = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sleep", "4"], cwd=self.repo,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                               env=env)
        time.sleep(2)
        apart = subprocess.Popen([self.program, "120"], start_new_session=True)
        try:
            _, err = job.communicate(timeout=120)
            self.assertEqual(job.returncode, 0, err)
            self.assertTrue(alive(apart.pid), "a program not the job's was ended")
            self.assertIn(f"running, not ended, not this job's: pid {apart.pid}", self.logged())
        finally:
            apart.kill()
            apart.wait()

    def test_one_the_job_started_apart_in_its_own_folder_is_the_jobs(self):
        # A host starts apart from what started it, in a session of its own (or as a launchd
        # job): only the run's own folder in its command says whose it is. The same host with
        # its socket elsewhere isn't tied to the job, and is said but left.
        host = self.fake_host()
        own = os.path.join(self.repo, "own")
        os.makedirs(own)
        mine = os.path.join(own, "cellix", "sessions", "ab", "1-2.sock")
        other = os.path.join(self.repo, "elsewhere", "3-2.sock")
        apart = ("python3 -I -c 'import os, sys; os.setsid(); os.execv(sys.argv[1], sys.argv[1:])'")
        ran = self.guard(f"{apart} {host} session-host {mine} & {apart} {host} session-host {other}",
                         own=own)
        try:
            self.assertEqual(ran.returncode, 70, ran.stderr)
            logged = self.logged()
            self.assertIn(f"session-host {mine}\n", logged)
            self.assertIn("left running, ended", logged)
            self.assertIn("running, not ended, not this job's", logged)
            out = subprocess.run(["pgrep", "-f", f"^{host} session-host {mine}"],
                                 capture_output=True, text=True)
            self.assertEqual(out.stdout.strip(), "", "the job's own outlived the sweep")
            out = subprocess.run(["pgrep", "-f", f"^{host} session-host {other}"],
                                 capture_output=True, text=True)
            self.assertNotEqual(out.stdout.strip(), "", "one not the job's was ended")
        finally:
            subprocess.run(["pkill", "-f", f"^{host} session-host"])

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


class Signals(unittest.TestCase):
    """What the reaper signals is still the process it found: a number since given to another
    is left alone, before TERM and before KILL alike (Codex's batch 7 review, 2)."""

    def setUp(self):
        import importlib.util
        here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "reap.py")
        spec = importlib.util.spec_from_file_location("reap", here)
        self.reap = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.reap)

    def test_a_number_given_to_another_process_is_not_signalled(self):
        found = {1: ("Fri Dec 19 03:00:00 2026", "a"), 2: ("Fri Dec 19 03:00:00 2026", "b"),
                 3: ("Fri Dec 19 03:00:00 2026", "c")}
        # 1 stays itself throughout; 2 is another process by the time it's asked to end; 3
        # ends on TERM and its number is taken before KILL.
        now = {1: [found[1]] * 9, 2: [("Fri Dec 19 03:01:00 2026", "zsh")] * 9,
               3: [found[3], ("Fri Dec 19 03:02:00 2026", "zsh")] + [("x", "y")] * 9}
        sent = []
        changed = self.reap.end(list(found.items()), kill=lambda p, s: sent.append((p, s)),
                                identity=lambda p: now[p].pop(0), wait=0.2)
        self.assertEqual(sent, [(1, signal.SIGTERM), (3, signal.SIGTERM), (1, signal.SIGKILL)])
        self.assertEqual(changed, {2})


if __name__ == "__main__":
    unittest.main()
