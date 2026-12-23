"""The guard finds what a job left running from programs built in its worktree, logs each with
the command that ends it, and fails a job that passed but left one. It never signals any of them:
a person or agent runs that command (claude-2, after three rounds of Codex's reviews on proving
what's the job's). What ended by itself in time, and what was running before the job began, isn't
said."""
import json
import os
import platform
import re
import shutil
import signal
import subprocess
import tempfile
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
GUARD = os.path.join(HERE, "guard.sh")
# A quiet machine (guard-fakes/README.md): the guard admits a job at once whatever the real
# machine's memory, load and disk, and these tests check its reaper, not its queue.
QUIET = os.path.join(HERE, "guard-fakes")
# A `ps` that says one marked process is resident at a set size, whatever the machine paged out.
RSS = os.path.join(QUIET, "rss")
# A `ps` that says a process named in a file started on 1 January 1970: another given its number.
RESTARTED = os.path.join(QUIET, "restarted")
UNPERMITTED = os.path.join(QUIET, "unpermitted")


def load_reap():
    import importlib.util
    spec = importlib.util.spec_from_file_location("reap", os.path.join(HERE, "reap.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def gone_within(pid, seconds=5):
    until = time.time() + seconds
    while alive(pid) and time.time() < until:
        time.sleep(0.05)
    return not alive(pid)


def checked_kill(pid):
    """A pattern for the command that ends `pid` only while it's the process that started when
    the log says: a number read from the log hours later may be another's (claude-review's
    guard recheck, N3)."""
    return (rf"^LC_ALL=C TZ=UTC ps -o lstart= -p {pid} \| grep -qx "
            rf"'[A-Z][a-z]{{2}} [A-Z][a-z]{{2}} [ 0-9]\d \d\d:\d\d:\d\d \d{{4}} \*' && kill {pid}$")


def ending(pid, start):
    """That command for `pid` started at `start` seconds."""
    when = time.strftime("%a %b %e %H:%M:%S %Y", time.gmtime(start))
    return f"LC_ALL=C TZ=UTC ps -o lstart= -p {pid} | grep -qx '{when} *' && kill {pid}"


def running(pattern):
    out = subprocess.run(["pgrep", "-f", pattern], capture_output=True, text=True)
    return [int(p) for p in out.stdout.split()]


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
        self.clean_up()
        self.dir.cleanup()

    def clean_up(self):
        """Ends what this test left, and only that: a process whose program is in this test's
        own folder, checked so just before it's signalled, never a number alone (Codex's
        reaper review, 5)."""
        reap = load_reap()
        system = reap.MacOS()
        mine = os.path.join(self.repo, "")

        def still(pid, proc, exe):
            try:
                now = system.info(pid)
                path = system.exe(pid) if now == proc else None
                return path == exe and system.info(pid) == proc
            except reap.Unsure:
                return False
        for _ in range(3):
            left = []
            for pid in system.pids():
                try:
                    proc, exe = system.info(pid), system.exe(pid)
                except reap.Unsure:
                    continue
                if proc and exe and exe.startswith(mine) and proc.uid == os.getuid():
                    left.append((pid, proc, exe))
            for pid, proc, exe in left:
                if still(pid, proc, exe):
                    os.kill(pid, signal.SIGKILL)
            if not left:
                return
            time.sleep(0.2)

    def started(self):
        if not os.path.exists(self.pids):
            return []
        with open(self.pids) as f:
            return [int(p) for p in f.read().split()]

    def guard(self, script, grace="3", timeout=300, path=None, own=None, guard=GUARD, more=None):
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": grace, "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1", "CELLIX_SCCACHE": "off",
               "PATH": f"{QUIET}:{os.environ['PATH']}"}
        env.pop("CELLIX_GUARD_OWN", None)
        env.pop("CARGO_TARGET_DIR", None)
        env.update(more or {})
        if own:
            env["CELLIX_GUARD_OWN"] = own
        if path:
            env["PATH"] = f"{path}:{env['PATH']}"
        env.pop("CI", None)
        # Started apart, as a server is: the job's own shell is long gone when it's looked for.
        job = f"( {script} > /dev/null 2>&1 & echo $! >> {self.pids} ); exit 0"
        # Into files, not pipes: a leftover started with the guard's output, as the first of
        # `a & b` is, holds a pipe open until it ends, and nothing ends it now.
        with tempfile.TemporaryFile("w+") as out, tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([guard, "--label", "reaptest", "--", "sh", "-c", job],
                                 cwd=self.repo, stdout=out, stderr=err, text=True, env=env,
                                 timeout=timeout)
            out.seek(0)
            err.seek(0)
            return subprocess.CompletedProcess(ran.args, ran.returncode, out.read(), err.read())

    def logged(self):
        if not os.path.exists(self.log):
            return ""
        with open(self.log) as f:
            return f.read()

    def end_command(self, pid):
        """The command the log gives to end what's left with pid at its top: last on its line,
        as it holds parentheses of its own."""
        found = re.findall(rf"left running: pid {pid} started [^\n]*; end it with: ([^\n]*)$",
                           self.logged(), re.M)
        self.assertEqual(len(found), 1, self.logged())
        return found[0]

    def test_a_leftover_built_here_is_logged_never_signalled_and_fails_the_job(self):
        ran = self.guard(f"{self.program} 120")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        [pid] = self.started()
        self.assertTrue(alive(pid), "a leftover was signalled")
        self.assertIn("leftover 120", self.logged())
        self.assertIn("nothing was signalled", ran.stderr)
        # The command it gives ends it, run deliberately.
        command = self.end_command(pid)
        self.assertRegex(command, checked_kill(pid))
        subprocess.run(["sh", "-c", command], check=True)
        self.assertTrue(gone_within(pid))

    def test_what_runs_under_a_leftover_is_named_and_in_its_command(self):
        # A child of this run's own: pgrep looks machine-wide, and another agent's run of this
        # test has a sleep of its own.
        child = f"121.{os.getpid()}"
        ran = self.guard(f"{self.program} 120 {child}")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        self.assertIn(f"(running: sleep {child})", self.logged())
        [pid] = self.started()
        children = running(f"^sleep {re.escape(child)}$")
        # The test's own: a sleep isn't a program built here, which is all clean_up ends.
        for child in children:
            self.addCleanup(os.kill, child, signal.SIGKILL)
        self.assertEqual(len(children), 1, children)
        self.assertTrue(alive(pid), "a leftover was signalled")
        self.assertRegex(self.end_command(pid),
                         checked_kill(pid)[:-1] + "; " + checked_kill(children[0])[1:])

    def test_one_run_through_a_link_elsewhere_is_found(self):
        elsewhere = tempfile.mkdtemp(dir="/tmp")
        try:
            link = os.path.join(elsewhere, "program")
            os.symlink(self.program, link)
            ran = self.guard(f"{link} 120")
            self.assertEqual(ran.returncode, 70, ran.stderr)
            [pid] = self.started()
            self.assertTrue(alive(pid), "a leftover was signalled")
            self.assertIn(f"left running: pid {pid}", self.logged())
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

    def test_a_program_built_where_the_target_folder_links_is_built_here(self):
        # claude-desk's #107 verify (22 December): its worktree's target was a link to another
        # worktree's, and a server a test left there wasn't counted, as the program's path,
        # resolved, wasn't under the link's own path. The target folder is resolved now.
        shared = os.path.join(self.repo, "shared-target")
        os.rename(os.path.join(self.repo, "target"), shared)
        os.symlink(shared, os.path.join(self.repo, "target"))
        ran = self.guard(f"{self.program} 120")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        [pid] = self.started()
        self.assertTrue(alive(pid), "a leftover was signalled")
        self.assertIn("leftover 120", self.logged())

    def test_a_program_built_where_cargo_target_dir_points_is_built_here(self):
        # The same verify built with CARGO_TARGET_DIR at the other worktree's target: what's
        # built is where the job's cargo was told, which the guard has as the job does.
        elsewhere = os.path.join(self.repo, "elsewhere")
        os.makedirs(os.path.join(elsewhere, "debug"))
        program = os.path.join(elsewhere, "debug", "leftover")
        shutil.copy2(self.program, program)
        ran = self.guard(f"{program} 120", more={"CARGO_TARGET_DIR": elsewhere})
        self.assertEqual(ran.returncode, 70, ran.stderr)
        self.assertIn(f"{program} 120", self.logged())
        # Without it, a program there is nobody's build.
        self.clean_up()
        ran = self.guard(f"{program} 120")
        self.assertEqual(ran.returncode, 0, ran.stderr)

    def test_the_runs_own_folder_counts_from_the_jobs_start_though_it_went_by_its_end(self):
        # What names the run's own folder is the job's, read as the job starts as well as once
        # it has ended: a folder taken away by its end, as a test takes its own, still names
        # what was started in it.
        host = self.fake_host()
        own = os.path.join(self.repo, "own")
        os.makedirs(own, mode=0o700)
        mine = os.path.join(own, "cellix", "sessions", "ab", "1-2.sock")
        apart = ("python3 -I -c 'import os, sys; os.setsid(); os.execv(sys.argv[1], sys.argv[1:])'")
        ran = self.guard(f"{apart} {host} session-host {mine} & sleep 1; rm -rf {own}", own=own)
        try:
            self.assertEqual(ran.returncode, 70, ran.stderr)
            self.assertRegex(self.logged(), rf"left running: pid \d+ [^\n]*: {host} session-host "
                                            rf"{mine}; end it with: ")
        finally:
            self.clean_up()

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
        self.assertIn(f"session-host {socket} (started by test terminal::a_leaky_one::workspace)"
                      "; end it with: ",
                      logged)
        self.assertIn(f"session-host {unnamed}; end it with: ", logged)
        self.assertNotIn("decoy", logged)
        self.assertNotIn("second line", logged)

    def test_a_name_that_isnt_a_file_stops_nothing(self):
        # A pipe where a name would be is passed by: opening it to read would wait forever,
        # before anything left running was said.
        host = self.fake_host()
        folder = os.path.join(self.repo, "sessions")
        os.makedirs(folder)
        sockets = [os.path.join(folder, f"{n}-2.sock") for n in (1, 3)]
        os.mkfifo(os.path.join(folder, "1-2.test"))
        ran = self.guard(f"{host} session-host {sockets[0]} & {host} session-host {sockets[1]}",
                         timeout=90)
        self.assertEqual(ran.returncode, 70, ran.stderr)
        for socket in sockets:
            self.assertIn(f"session-host {socket}; end it with: ", self.logged())
        self.assertEqual(len(running(f"^{host} session-host")), 2, "a leftover was signalled")

    def test_a_listing_that_failed_is_not_taken_for_nothing_left(self):
        # A reaper that couldn't list processes: what's running is unknown, which fails the
        # job and says so, never as a count of what was ended. The guard, beside a reaper that
        # fails as one does then.
        harness = os.path.join(self.repo, "harness")
        os.makedirs(harness)
        shutil.copy(GUARD, harness)
        with open(os.path.join(harness, "reap.py"), "w") as f:
            f.write("import sys\nif sys.argv[1:2] != ['started']:\n    sys.exit(3)\n")
        ran = self.guard("true", guard=os.path.join(harness, "guard.sh"))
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
        self.assertEqual(len(running(f"^{host} session-host")), 2, "a leftover was signalled")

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
        self.assertIn(f"session-host {sockets[0]} (started by test tests::behind_a_pipe)"
                      "; end it with: ", logged)
        self.assertIn(f"session-host {sockets[1]}; end it with: ", logged)
        self.assertEqual(len(running(f"^{host} session-host")), 2, "a leftover was signalled")

    def test_a_program_started_apart_during_the_job_is_left_alone_and_said(self):
        # Started by hand from this worktree while a job ran, as a person's own Cellix or a peer
        # job is: built here and started after the job, but not the job's, so not ended
        # (Codex's batch 7 review, 2).
        env = self.env()
        began = os.path.join(self.repo, "began")
        job = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sh", "-c",
                                f"touch {began}; sleep 4"], cwd=self.repo,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                               env=env)
        # Once the job runs: the guard may wait to be admitted.
        deadline = time.time() + 150
        while not os.path.exists(began):
            self.assertLess(time.time(), deadline, "the job never started")
            time.sleep(0.05)
        apart = subprocess.Popen([self.program, "120"], start_new_session=True)
        try:
            _, err = job.communicate(timeout=120)
            self.assertEqual(job.returncode, 0, err)
            self.assertTrue(alive(apart.pid), "a program not the job's was signalled")
            self.assertIn(f"running, not this job's: pid {apart.pid}", self.logged())
        finally:
            apart.kill()
            apart.wait()

    def test_one_the_job_started_apart_in_its_own_folder_is_the_jobs(self):
        # A host starts apart from what started it, in a session of its own (or as a launchd
        # job): only the run's own folder in its command says whose it is. The same host with
        # its socket elsewhere isn't tied to the job: it's said, and doesn't fail it.
        host = self.fake_host()
        own = os.path.join(self.repo, "own")
        os.makedirs(own, mode=0o700)
        mine = os.path.join(own, "cellix", "sessions", "ab", "1-2.sock")
        # Naming the folder inside another path isn't naming it.
        other = os.path.join(self.repo, "elsewhere", "copy" + own, "3-2.sock")
        apart = ("python3 -I -c 'import os, sys; os.setsid(); os.execv(sys.argv[1], sys.argv[1:])'")
        ran = self.guard(f"{apart} {host} session-host {mine} & {apart} {host} session-host {other}",
                         own=own)
        try:
            self.assertEqual(ran.returncode, 70, ran.stderr)
            logged = self.logged()
            self.assertRegex(logged, rf"left running: pid \d+ [^\n]*: {host} session-host "
                                     rf"{mine}; end it with: ")
            self.assertRegex(logged,
                             rf"running, not this job's: pid \d+ [^\n]*: {host} session-host "
                             rf"{other}; end it with: ")
            self.assertIn("left 1 program(s)", ran.stderr)
            self.assertEqual(len(running(f"^{host} session-host {mine}")), 1, "it was signalled")
            self.assertEqual(len(running(f"^{host} session-host {other}")), 1, "it was signalled")
        finally:
            self.clean_up()

    def test_clean_up_leaves_a_number_that_isnt_this_tests_alone(self):
        # A stale number in the test's list, now another process's: not signalled.
        other = subprocess.Popen(["sleep", "120"])
        try:
            with open(self.pids, "w") as f:
                f.write(f"{other.pid}\n")
            self.clean_up()
            self.assertTrue(alive(other.pid))
        finally:
            other.kill()
            other.wait()

    def test_a_leftover_holding_the_guards_output_doesnt_hold_its_caller(self):
        # A leftover started with the job's own output kept the pipe a caller read the guard
        # through, as verify's tee does, open until it ended: verify waited on it forever once
        # nothing ended it (claude-review of 99f7baec, 1). The guard's output closes with it.
        env = self.env()
        job = f"echo before; {self.program} 120 & echo $! >> {self.pids}; exit 0"
        guard = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                                 cwd=self.repo, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE, text=True, env=env)
        try:
            code = guard.wait(timeout=150)
            out, err = guard.communicate(timeout=10)
        finally:
            if guard.poll() is None:
                guard.kill()
        self.assertEqual(code, 70, err)
        self.assertIn("before", out)
        [pid] = self.started()
        self.assertTrue(alive(pid), "a leftover was signalled")

    def test_a_peer_job_in_the_worktree_doesnt_stop_the_look(self):
        # Another job holding a slot in this worktree: what this job left is still looked for,
        # by its own group and folder, and fails it (claude-review of 99f7baec, 5).
        peer = os.path.join(self.repo, ".git", "cellix-guard", "lock.2")
        os.makedirs(peer)
        with open(os.path.join(peer, "pid"), "w") as f:
            f.write(f"{os.getpid()}\n")
        with open(os.path.join(peer, "top"), "w") as f:
            f.write(f"{self.repo}\n")
        ran = self.guard(f"{self.program} 120")
        self.assertEqual(ran.returncode, 70, ran.stderr)
        [pid] = self.started()
        self.assertIn(f"left running: pid {pid}", self.logged())

    def test_a_timed_out_job_is_stopped_by_its_group_and_nothing_outside_it(self):
        # The job's own child is ended with it; one the job started in a session of its own is
        # outside its group, and isn't, though it's a descendant: the guard stops a job by its
        # group, never by walking numbers (Codex's c4ee578d review, 6; claude-2).
        env = self.env()
        tag = os.getpid()
        apart = ("python3 -I -c 'import os, sys; os.setsid(); "
                 "os.execv(\"/bin/sleep\", [\"sleep\", sys.argv[1]])'")
        job = (f"sleep 300.{tag} & echo $! >> {self.pids}; "
               f"{apart} 301.{tag} & echo $! >> {self.pids}; wait")
        with tempfile.TemporaryFile("w+") as out, tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--timeout", "3", "--label", "reaptest", "--",
                                  "sh", "-c", job], cwd=self.repo, stdout=out, stderr=err,
                                 env=env, timeout=150)
            err.seek(0)
            said = err.read()
        pids = self.started()
        for pid in pids:
            self.addCleanup(lambda p=pid: alive(p) and os.kill(p, signal.SIGKILL))
        self.assertEqual(ran.returncode, 124, said)
        self.assertEqual(len(pids), 2, said)
        own, decoy = pids
        self.assertTrue(gone_within(own), "the job's own child outlived its stop")
        self.assertTrue(alive(decoy), "one outside the job's group was signalled")

    def env(self):
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": "1", "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env["PATH"] = f"{QUIET}:{env['PATH']}"
        env.pop("CI", None)
        env.pop("CELLIX_GUARD_OWN", None)
        return env

    def test_a_leftover_writing_faster_than_the_guard_is_read_doesnt_hold_it(self):
        # The relay copied until a read found nothing more, so a leftover writing into the
        # job's output faster than the guard's reader took it held the guard, and its slot,
        # for good (claude-review's guard recheck, N1). What it writes once the job has ended
        # isn't the job's output: the relay copies what was there then, and stops.
        # A little, then it says it's writing, and writes on at 640 KB a second, ten times
        # what the guard's reader takes, so even slowed on a busy machine it outpaces it.
        ready = os.path.join(self.repo, "writing")
        writer = (f"python3 -I -c 'import sys, time; sys.stdout.write(\"w\" * 102400); "
                  f"sys.stdout.flush(); open(\"{ready}\", \"w\").close(); "
                  "[(sys.stdout.write(\"w\" * 32768), sys.stdout.flush(), time.sleep(0.05)) "
                  "for _ in range(4000)]'")
        # It ends while the writer writes.
        job = (f"echo before; {writer} & echo $! >> {self.pids}; "
               f"until [ -e {ready} ]; do sleep 0.05; done; exit 0")
        guard = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                                 cwd=self.repo, stdout=subprocess.PIPE,
                                 stderr=subprocess.DEVNULL, env=self.env())
        self.addCleanup(guard.stdout.close)
        self.addCleanup(lambda: guard.poll() is None and guard.kill())
        # 64 KB a second: what the job wrote before it ended takes 20 s at most.
        got, until = b"", time.time() + 60
        while time.time() < until:
            chunk = guard.stdout.read1(8192)
            if not chunk:
                break
            got += chunk
            time.sleep(0.125)
        for pid in self.started():
            self.addCleanup(lambda p=pid: alive(p) and os.kill(p, signal.SIGKILL))
        self.assertLess(time.time(), until, "the guard's output never ended")
        self.assertEqual(guard.wait(timeout=10), 0)
        self.assertTrue(got.startswith(b"before"), got[:40])

    def test_a_relay_folder_that_cant_be_written_doesnt_hold_the_guard(self):
        # The guard and its relay said "done" and "copied" with files in the relay's folder:
        # on a full disk neither could be made, and each waited on the other for good
        # (claude-review of 2f523193, 1). Its folder unwritable, as a full disk leaves it.
        state = os.path.join(self.repo, ".git", "cellix-guard")
        self.addCleanup(lambda: subprocess.run(
            f"chmod -R u+w {state}/out.* 2>/dev/null", shell=True))
        job = f"chmod 500 {state}/out.*; echo kept; exit 0"
        guard = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                                 cwd=self.repo, stdout=subprocess.PIPE,
                                 stderr=subprocess.DEVNULL, env=self.env())
        self.addCleanup(lambda: guard.poll() is None and guard.kill())
        try:
            out, _ = guard.communicate(timeout=60)
        except subprocess.TimeoutExpired:
            self.fail("the guard and its relay waited on each other")
        self.assertEqual(guard.returncode, 0)
        self.assertIn(b"kept", out)

    def test_output_comes_through_where_a_pipe_cant_say_what_it_holds(self):
        # FIONREAD failing said nothing was there, and the job's output was lost (claude-review
        # of 2f523193, 2); a read of what's there stands in for it.
        env = {**self.env(), "CELLIX_GUARD_FIONREAD_FOR_TEST": "0"}
        ran = subprocess.run([GUARD, "--label", "reaptest", "--", "sh", "-c",
                              "echo said; seq 1 20000 | tail -1"],
                             cwd=self.repo, capture_output=True, env=env, timeout=120)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.split(), [b"said", b"20000"])

    def test_memory_held_apart_from_the_group_counts_and_is_listed_after_the_stop(self):
        # What a PTY test drives runs in a session of its own: counted to the budget, a leak
        # there stops the job, whose group is stopped; what holds the memory apart from it is
        # listed with what it holds and the command that ends it, never signalled (claude-review
        # of fb7c9285, N2). `ps` says the child is resident at 400 MB: a real 400 MB, on a
        # machine whose swap was full, read as 10 MB, and the job was never stopped (claude-2).
        mark = f"held-apart-{os.getpid()}"
        env = {**self.env(), "CELLIX_FAKE_RSS_MARK": mark, "CELLIX_FAKE_RSS_KB": str(400 << 10)}
        env["PATH"] = f"{RSS}:{env['PATH']}"
        held = f"python3 -I -c 'import os, time; os.setsid(); time.sleep(60)' {mark}"
        job = f"{held} & echo $! >> {self.pids}; sleep 30; exit 0"
        with tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--mem-mb", "200", "--label", "reaptest", "--",
                                  "sh", "-c", job], cwd=self.repo, stdout=subprocess.DEVNULL,
                                 stderr=err, env=env, timeout=150)
            err.seek(0)
            said = err.read()
        [apart] = self.started()
        self.addCleanup(lambda: alive(apart) and os.kill(apart, signal.SIGKILL))
        self.assertEqual(ran.returncode, 137, said)
        self.assertIn("over memory budget", said)
        self.assertTrue(alive(apart), "the stop reached one outside the job's group")
        found = re.findall(rf"^guard: still running apart from the job's group: pid {apart} "
                           rf"started [^\n]*, holding (\d+) MB,[^\n]*; end it with: ([^\n]*)$",
                           said, re.M)
        self.assertEqual(len(found), 1, said)
        self.assertEqual(int(found[0][0]), 400, said)
        subprocess.run(["sh", "-c", found[0][1]], check=True)
        self.assertTrue(gone_within(apart))

    def test_memory_held_in_the_jobs_group_by_one_its_parent_left_counts(self):
        # sccache's server forks itself off and its parent exits: it runs on in the job's group
        # under launchd, with every rustc it starts, and the budget, counting only what descends
        # from the job, read none of it (claude-ports' #140). Whatever is in the job's group
        # counts, with what descends from it, and the group's stop ends it.
        mark = f"left-in-group-{os.getpid()}"
        env = {**self.env(), "CELLIX_FAKE_RSS_MARK": mark, "CELLIX_FAKE_RSS_KB": str(400 << 10)}
        env["PATH"] = f"{RSS}:{env['PATH']}"
        held = f"python3 -I -c 'import time; time.sleep(60)' {mark}"
        job = f"( {held} & echo $! >> {self.pids} ); sleep 30; exit 0"
        with tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--mem-mb", "200", "--label", "reaptest", "--",
                                  "sh", "-c", job], cwd=self.repo, stdout=subprocess.DEVNULL,
                                 stderr=err, env=env, timeout=150)
            err.seek(0)
            said = err.read()
        [left] = self.started()
        self.addCleanup(lambda: alive(left) and os.kill(left, signal.SIGKILL))
        self.assertEqual(ran.returncode, 137, said)
        self.assertIn("over memory budget: 4", said)
        self.assertTrue(gone_within(left), "the group's stop left it running")

    def test_a_group_whose_leader_ended_just_before_the_stop_is_still_stopped(self):
        # The leader can end while the guard samples a timed-out job; the rest of its group
        # still runs past its time, and the group's number can't be another's while any of it
        # does (claude-review of fb7c9285, 1).
        deps = os.path.join(self.repo, "target", "debug", "deps")
        os.makedirs(deps)
        sampled = os.path.join(deps, "slow-0123")
        shutil.copy(self.program, sampled)
        tag = os.getpid()
        job = (f"{sampled} 30 & sleep 300.{tag} & echo $! >> {self.pids}; sleep 3; exit 0")
        with tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--timeout", "2", "--label", "reaptest", "--",
                                  "sh", "-c", job], cwd=self.repo, stdout=subprocess.DEVNULL,
                                 stderr=err, env=self.env(), timeout=150)
            err.seek(0)
            said = err.read()
        [member] = self.started()
        self.addCleanup(lambda: alive(member) and os.kill(member, signal.SIGKILL))
        self.assertEqual(ran.returncode, 124, said)
        self.assertTrue(gone_within(member), "the rest of the group ran on past its timeout")

    def test_a_stop_signals_nothing_once_the_groups_number_is_anothers(self):
        # Once all of the job's group has ended, and bash has taken its leader's exit, the
        # group's number can go to another process that makes a group of its own, as another
        # worktree's guard does for its job, and a stop then signalled that one (claude-2's
        # 0.40 check). Here `ps` says the leader started at another time once the job has named
        # it, as one given its number since would: the stop signals nothing and says so, and
        # the job, really the test's, runs on to its end.
        restarted = os.path.join(self.repo, "restarted")
        done = os.path.join(self.repo, "done")
        env = {**self.env(), "CELLIX_FAKE_RESTARTED": restarted}
        env["PATH"] = f"{RESTARTED}:{env['PATH']}"
        # Named a second in, once the guard has read when the leader really started.
        job = f"sleep 1; echo $PPID > {restarted}; sleep 4; touch {done}"
        with tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--timeout", "2", "--label", "reaptest", "--",
                                  "sh", "-c", job], cwd=self.repo, stdout=subprocess.DEVNULL,
                                 stderr=err, env=env, timeout=150)
            err.seek(0)
            said = err.read()
        with open(restarted) as f:
            leader = f.read().strip()
        self.assertEqual(ran.returncode, 124, said)
        self.assertIn(f"guard: process group {leader} is another process's now, started "
                      "Thu Jan  1 00:00:00 1970 UTC: the job's had ended, and nothing was "
                      "signalled", said)
        self.assertTrue(os.path.exists(done), "the stop signalled the number's new holder")

    def test_a_group_none_of_which_can_be_signalled_is_said_not_taken_as_gone(self):
        # #188 (claude-gate, 22 December): a stop looked whether the job's group was there by
        # signalling it 0, and took a failure as its having gone. A group whose every process
        # left runs as another user, as a setuid program that took on its owner's does, fails
        # that too, and was passed over in silence. Here the system's answer is the stand-in
        # `kill`'s: the stop says the group is there and can't be signalled, and stops nothing.
        done = os.path.join(self.repo, "done")
        env = {**self.env(), "CELLIX_GUARD_KILL_FOR_TEST": os.path.join(UNPERMITTED, "kill")}
        with tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--timeout", "2", "--label", "reaptest", "--",
                                  "sh", "-c", f"sleep 5; touch {done}"], cwd=self.repo,
                                 stdout=subprocess.DEVNULL, stderr=err, env=env, timeout=150)
            err.seek(0)
            said = err.read()
        self.assertEqual(ran.returncode, 124, said)
        self.assertRegex(said, r"guard: process group \d+ is still there, but none of it can be "
                               r"signalled: [^\n]*nothing was stopped")
        self.assertRegex(self.logged(), r"its process group couldn't be signalled")
        self.assertTrue(os.path.exists(done), "the stop signalled it all the same")

    def test_a_stop_once_the_job_has_ended_signals_nothing_it_left(self):
        # The guard's stop, as its output is copied on once the job has ended, ended what the
        # job left in its group, by a number that could be another's by then (claude-2's 0.40
        # check). What the job left is listed, never signalled, and a stop then is no
        # different. Its leftover writes on, and nobody reads the guard: the copying holds it
        # there for as long as the test wants.
        # It ends once the leftover has written more than a pipe holds, so the copying is held.
        job = f"yes left-{os.getpid()} & echo $! >> {self.pids}; sleep 2; exit 0"
        err = tempfile.TemporaryFile("w+")
        self.addCleanup(err.close)
        guard = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                                 cwd=self.repo, stdout=subprocess.PIPE, stderr=err,
                                 env=self.env())
        self.addCleanup(lambda: guard.poll() is None and guard.kill())
        self.addCleanup(guard.stdout.close)
        until = time.time() + 30
        while not self.started() and time.time() < until:
            time.sleep(0.1)
        [left] = self.started()
        self.addCleanup(lambda: alive(left) and os.kill(left, signal.SIGKILL))
        # The job's leader ends after 2 s, which the guard sees within its half-second look.
        time.sleep(10)
        self.assertIsNone(guard.poll(), "the guard wasn't held copying the job's output")
        guard.send_signal(signal.SIGTERM)
        code = guard.wait(timeout=30)
        err.seek(0)
        self.assertEqual(code, 130, err.read())
        self.assertTrue(alive(left), "a stop once the job had ended signalled what it left")

    def test_a_leftover_writing_on_once_the_guard_has_gone_finds_its_output_closed(self):
        # The job's output is a pipe of the guard's own: once the guard has looked and gone,
        # a leftover writing on is told its reader has gone, as by any pipe's, rather than
        # filling a file no one can see for as long as it runs (claude-2, on fb7c9285).
        broken = os.path.join(self.repo, "broken")
        writer = ("python3 -I -c 'import sys, time\n"
                  "try:\n"
                  "    while True: sys.stdout.write(\"w\" * 4096); sys.stdout.flush(); "
                  "time.sleep(0.01)\n"
                  f"except BrokenPipeError: open(\"{broken}\", \"w\").close(); time.sleep(60)'")
        job = f"{writer} & echo $! >> {self.pids}; sleep 0.5; exit 0"
        with tempfile.TemporaryFile("w+") as err:
            guard = subprocess.Popen([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                                     cwd=self.repo, stdout=subprocess.PIPE, stderr=err,
                                     env=self.env())
            guard.stdout.read()
            guard.stdout.close()
            self.assertEqual(guard.wait(timeout=60), 0)
        for pid in self.started():
            self.addCleanup(lambda p=pid: alive(p) and os.kill(p, signal.SIGKILL))
        until = time.time() + 10
        while not os.path.exists(broken) and time.time() < until:
            time.sleep(0.1)
        self.assertTrue(os.path.exists(broken), "the leftover's writes went on into a file")

    def test_a_memory_stop_says_what_runs_apart_from_the_group_and_how_to_end_it(self):
        # Stopped for memory, the job's group ends; what it started in a session of its own
        # doesn't, and is said with what it holds and a command that ends it only while it's
        # that process (claude-review's guard recheck, N2; claude-2).
        apart = ("python3 -I -c 'import os, sys; os.setsid(); "
                 "os.execv(sys.argv[1], sys.argv[1:])'")
        # `ps` says it's resident at 400 MB, as in the test above: a real 400 MB, with swap
        # nearly full, wasn't, and the job ran its minute out (0.39.2's verify).
        mark = f"held-in-group-{os.getpid()}"
        env = {**self.env(), "CELLIX_FAKE_RSS_MARK": mark, "CELLIX_FAKE_RSS_KB": str(400 << 10)}
        env["PATH"] = f"{RSS}:{env['PATH']}"
        big = f"python3 -I -c 'import time; time.sleep(60)' {mark}"
        job = f"{apart} {self.program} 300 & echo $! >> {self.pids}; sleep 1; {big}; exit 0"
        with tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, "--mem-mb", "200", "--label", "reaptest", "--",
                                  "sh", "-c", job], cwd=self.repo, stdout=subprocess.DEVNULL,
                                 stderr=err, env=env, timeout=150)
            err.seek(0)
            said = err.read()
        [pid] = self.started()
        self.assertEqual(ran.returncode, 137, said)
        self.assertTrue(alive(pid), "the stop reached one outside the job's group")
        found = re.findall(rf"^guard: still running apart from the job's group: pid {pid} "
                           rf"started [^\n]*; end it with: ([^\n]*)$", said, re.M)
        self.assertEqual(len(found), 1, said)
        self.assertIn(f"still running apart from the job's group: pid {pid}", self.logged())
        self.assertRegex(found[0], checked_kill(pid))
        subprocess.run(["sh", "-c", found[0]], check=True)
        self.assertTrue(gone_within(pid))

    def test_a_checked_end_command_leaves_a_number_another_process_has_now_alone(self):
        other = subprocess.Popen([self.program, "120"])
        self.addCleanup(lambda: (other.kill(), other.wait()))
        time.sleep(1.5)
        # The log's start for that number, from a process that had it before this one.
        command = ending(other.pid, time.time() - 3600)
        subprocess.run(["sh", "-c", command])
        time.sleep(0.3)
        self.assertIsNone(other.poll(), "a number another process has now was signalled")

    def test_a_terminal_the_guard_was_given_stays_the_jobs(self):
        # Only what isn't a terminal goes through the guard's files: cargo keeps its colours
        # and progress on a terminal with the other stream piped (claude-review's guard
        # recheck, N3).
        import pty
        for tty_fd, name in ((1, "stdout"), (2, "stderr")):
            other = 3 - tty_fd
            main, side = pty.openpty()
            try:
                job = f"[ -t {tty_fd} ] && echo kept >&{other} || echo lost >&{other}"
                streams = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE}
                streams[name] = side
                ran = subprocess.run([GUARD, "--label", "reaptest", "--", "sh", "-c", job],
                                     cwd=self.repo, env=self.env(), timeout=150, **streams,
                                     text=True)
            finally:
                os.close(side)
                os.close(main)
            told = ran.stderr if tty_fd == 1 else ran.stdout
            self.assertEqual(told.strip().splitlines()[-1:], ["kept"], (name, told))

    def test_a_live_peer_guards_group_is_read_from_its_lock(self):
        state = os.path.join(self.repo, ".git", "cellix-guard")
        reap = load_reap()

        def lock(name, pid, group):
            os.makedirs(os.path.join(state, name))
            with open(os.path.join(state, name, "pid"), "w") as f:
                f.write(f"{pid}\n")
            if group is not None:
                with open(os.path.join(state, name, "group"), "w") as f:
                    f.write(f"{group}\n")
        dead = subprocess.Popen(["true"])
        dead.wait()
        lock("lock", os.getpid(), 40)          # this guard's own
        lock("lock.2", os.getpid(), 41)        # a live peer's
        lock("lock.3", dead.pid, 42)           # a guard that's gone
        lock("lock.4", os.getpid(), None)      # one from before groups were written
        self.assertEqual(reap.peer_groups(state, os.path.join(state, "lock")), {41})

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

    def told(self, argv, env, timeout=150):
        with tempfile.TemporaryFile("w+") as out, tempfile.TemporaryFile("w+") as err:
            ran = subprocess.run([GUARD, *argv], cwd=self.repo, stdout=out, stderr=err,
                                 env=env, timeout=timeout)
            out.seek(0)
            err.seek(0)
            return subprocess.CompletedProcess(ran.args, ran.returncode, out.read(), err.read())

    def a_persons_home(self):
        """A stand-in for the person's own home: outside /tmp, as theirs is, never theirs. Not
        in TMPDIR: `harness/x verify` runs this with one under /tmp."""
        home = tempfile.mkdtemp(prefix="person", dir=os.path.realpath("/var/tmp"))
        self.addCleanup(shutil.rmtree, home, True)
        self.assertFalse(home.startswith(("/tmp/", "/private/tmp/")), home)
        os.makedirs(os.path.join(home, ".cargo"))
        os.makedirs(os.path.join(home, ".rustup"))
        with open(os.path.join(home, ".gitconfig"), "w") as f:
            f.write("[user]\n\tname = Person\n")
        env = self.env()
        for name in ("XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME",
                     "CARGO_HOME", "RUSTUP_HOME", "GIT_CONFIG_GLOBAL"):
            env.pop(name, None)
        env.update(HOME=home, TMPDIR=home,
                   CELLIX_AGENT="lead", CLAUDE_CONFIG_DIR=os.path.join(home, ".claude"))
        return home, env

    SAID = ("HOME XDG_CACHE_HOME XDG_DATA_HOME XDG_CONFIG_HOME XDG_STATE_HOME TMPDIR "
            "CARGO_HOME RUSTUP_HOME GIT_CONFIG_GLOBAL CELLIX_GUARD_OWN CELLIX_AGENT "
            "CLAUDE_CONFIG_DIR").split()

    def environment_of(self, home, env, *argv):
        said = os.path.join(self.repo, "said")
        script = "for n in " + " ".join(self.SAID) + "; do eval \"echo $n=\\${$n:-}\"; done > " + said
        ran = self.told(["--label", "hometest", "--", "sh", "-c", script, *argv], env)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        with open(said) as f:
            return dict(line.rstrip("\n").split("=", 1) for line in f)

    def test_a_test_job_never_has_the_persons_home_cache_or_data(self):
        # #166: run outside harness/x, tests reached the person's own Cellix and rewrote the
        # plugin their Claude Code loads. A job that runs tests gets folders of its own.
        home, env = self.a_persons_home()
        got = self.environment_of(home, env, "cargo", "test")
        cache = got["XDG_CACHE_HOME"]
        self.assertTrue(cache.startswith("/tmp/cxg."), got)
        self.assertEqual(got["TMPDIR"], cache)
        self.assertEqual(got["CELLIX_GUARD_OWN"], cache)
        self.assertEqual(got["HOME"], f"{cache}/home")
        self.assertEqual(got["XDG_DATA_HOME"], f"{cache}/home/.local/share")
        self.assertEqual(got["XDG_CONFIG_HOME"], f"{cache}/home/.config")
        self.assertEqual(got["XDG_STATE_HOME"], f"{cache}/home/.local/state")
        # Cargo, rustup and Git's identity stay the person's.
        self.assertEqual(got["CARGO_HOME"], f"{home}/.cargo")
        self.assertEqual(got["RUSTUP_HOME"], f"{home}/.rustup")
        self.assertEqual(got["GIT_CONFIG_GLOBAL"], f"{home}/.gitconfig")
        # What reaches their running Cellix or Claude Code is gone.
        self.assertEqual(got["CELLIX_AGENT"], "")
        self.assertEqual(got["CLAUDE_CONFIG_DIR"], "")
        self.assertFalse(os.path.exists(cache), "the job's stand-in outlived it")

    def test_a_test_binary_or_example_is_a_test_job_too(self):
        home, env = self.a_persons_home()
        for argv in (["target/debug/deps/cellix-0123", "--exact"],
                     ["target/debug/examples/snapshot"],
                     ["cargo", "run", "--example", "snapshot"]):
            got = self.environment_of(home, env, *argv)
            self.assertTrue(got["HOME"].startswith("/tmp/cxg."), (argv, got))

    def test_a_runs_own_cache_under_tmp_is_kept(self):
        home, env = self.a_persons_home()
        cache = tempfile.mkdtemp(prefix="cxc.", dir="/tmp")
        self.addCleanup(shutil.rmtree, cache, True)
        env.update(XDG_CACHE_HOME=cache, CELLIX_GUARD_OWN=cache)
        got = self.environment_of(home, env, "cargo", "test")
        self.assertEqual(got["XDG_CACHE_HOME"], cache)
        self.assertEqual(got["TMPDIR"], cache)
        self.assertEqual(got["HOME"], f"{cache}/home")
        self.assertTrue(os.path.isdir(cache), "a run's own cache is the run's to remove")

    def test_a_job_that_runs_no_tests_keeps_its_environment(self):
        home, env = self.a_persons_home()
        got = self.environment_of(home, env, "cargo", "build")
        self.assertEqual(got["HOME"], home)
        self.assertEqual(got["CELLIX_AGENT"], "lead")

    def stoppable(self, seconds):
        """A job that writes `termed`, `seconds` after a TERM, and allocates as it waits."""
        termed = os.path.join(self.repo, "termed")
        script = ("import signal, sys, time\n"
                  "def term(*_):\n"
                  f"    time.sleep({seconds})\n"
                  f"    open({termed!r}, 'w').write('cleaned up')\n"
                  "    sys.exit(1)\n"
                  "signal.signal(signal.SIGTERM, term)\n"
                  "held = []\n"
                  "while True:\n"
                  "    if len(held) < int(sys.argv[1]):\n"
                  "        page = bytearray(8 << 20)\n"
                  "        page[::4096] = b'x' * len(range(0, len(page), 4096))\n"
                  "        held.append(page)\n"
                  # Used again each round: on a Mac short of memory, pages left alone are
                  # compressed at once, and the job never measures over its budget.
                  "    for page in held:\n"
                  "        page[::4096] = b'x' * len(range(0, len(page), 4096))\n"
                  "    time.sleep(0.1)\n")
        return termed, ["python3", "-I", "-c", script]

    def test_a_job_stopped_for_its_time_has_a_few_seconds_to_clean_up(self):
        # perf.py, stopped for its timeout, left a server and its hosts running for days: two
        # seconds weren't enough for its cleanup to end them (#166).
        termed, job = self.stoppable(3)
        ran = self.told(["--timeout", "3", "--label", "reaptest", "--", *job, "0"], self.env())
        self.assertEqual(ran.returncode, 124, ran.stderr)
        self.assertTrue(os.path.exists(termed), "the job wasn't given time to clean up")

    def test_a_job_over_memory_is_killed_at_once(self):
        # Time to clean up is time to grow further: over its budget, a job gets KILL alone.
        termed, job = self.stoppable(0)
        ran = self.told(["--mem-mb", "200", "--label", "reaptest", "--", *job, "40"], self.env())
        self.assertEqual(ran.returncode, 137, ran.stderr)
        self.assertIn("over memory budget", ran.stderr)
        self.assertFalse(os.path.exists(termed), "a job over memory was sent TERM first")


ME = 501
TOP = "/w"
BUILT = "/w/target/debug/cellix"
OWN = "/tmp/cxc.ABC"


class Table:
    """A process table the reaper reads as it would the system's, with what happens between
    reads: `on[(read, pid, n)]` runs before the nth such read of pid, `on[("pids", n)]` before
    the nth listing. One in `failing` can't be read, and one read, as `("exe", pid)`, in
    `unreadable` fails. A signal, should anything send one, is only recorded."""

    def __init__(self, reap, procs):
        self.reap = reap
        self.procs = {pid: dict(p) for pid, p in procs.items()}
        self.on, self.reads, self.failing, self.sent = {}, {}, set(), []
        self.unreadable = set()

    def _read(self, what, pid):
        n = self.reads[(what, pid)] = self.reads.get((what, pid), 0) + 1
        hook = self.on.pop((what, pid, n), None)
        if hook:
            hook(self)
        if pid in self.failing or (what, pid) in self.unreadable:
            raise self.reap.Unsure(f"pid {pid} can't be read")
        return self.procs.get(pid)

    def pids(self):
        n = self.reads["pids"] = self.reads.get("pids", 0) + 1
        hook = self.on.pop(("pids", n), None)
        if hook:
            hook(self)
        return sorted(self.procs)

    def info(self, pid):
        p = self._read("info", pid)
        return p and self.reap.Proc(pid, p["ppid"], p["pgid"], p.get("uid", ME), p["start"])

    def exe(self, pid):
        p = self._read("exe", pid)
        return p and p["exe"]

    def cwd(self, pid):
        p = self._read("cwd", pid)
        return p and p.get("cwd", "/")

    def argv(self, pid):
        p = self._read("argv", pid)
        return p and p.get("argv", [p["exe"]])

    def kill(self, pid, sig):
        self.sent.append((pid, sig))


def proc(ppid=1, pgid=10, start=(150, 0), exe=BUILT, **more):
    return {"ppid": ppid, "pgid": pgid, "start": start, "exe": exe, **more}


class Vanished(unittest.TestCase):
    """A process that ends between being listed and being read is gone, not unsure.
    claude-ports' verify on 2c3f52d4 failed a job that passed: one of this user's processes,
    started during the job and listed, ended before its program was read, and proc_pidpath
    said ENOENT ("reading pid 40987's program failed, errno 2", exit 70)."""

    ENOENT = 2

    def setUp(self):
        self.reap = load_reap()
        self.system = reap = self.reap.MacOS()
        self.proc = subprocess.Popen(["sleep", "60"])
        self.addCleanup(lambda: self.proc.poll() is None and (self.proc.kill(), self.proc.wait()))

    def failing(self, name, flavor=None, end=True):
        """libproc whose `name` call, for the stand-in process (and `flavor` where given), ends
        that process first if `end`, then fails with ENOENT as an exiting process's read does."""
        real, system, proc, enoent = self.system.lib, self.system, self.proc, self.ENOENT

        class Lib:
            def __getattr__(self, attr):
                return getattr(real, attr)

        def call(pid, *rest):
            if pid == proc.pid and (flavor is None or rest[0] == flavor):
                if end and proc.poll() is None:
                    proc.kill()
                    proc.wait()
                system.c.set_errno(enoent)
                return 0
            return getattr(real, name)(pid, *rest)
        lib = Lib()
        setattr(lib, name, call)
        system.lib = lib

    def test_a_program_read_after_the_process_ended_is_none(self):
        self.failing("proc_pidpath")
        self.assertIsNone(self.system.exe(self.proc.pid))

    def test_a_folder_read_after_the_process_ended_is_none(self):
        self.failing("proc_pidinfo", flavor=self.system.PIDVNODEPATHINFO)
        self.assertIsNone(self.system.cwd(self.proc.pid))

    def test_a_program_that_cant_be_read_of_one_still_running_is_unsure(self):
        self.failing("proc_pidpath", end=False)
        with self.assertRaises(self.reap.Unsure):
            self.system.exe(self.proc.pid)
        self.assertIsNone(self.proc.poll())

    def test_a_look_doesnt_count_one_that_ended_while_it_was_read(self):
        self.failing("proc_pidpath")
        first = self.system.info(self.proc.pid)
        snap = self.reap.snapshot(self.system, os.getuid(), self.reap.started(first) - 1)
        self.assertNotIn(self.proc.pid, snap.unsure)
        self.assertNotIn(self.proc.pid, snap.procs)


class Report(unittest.TestCase):
    """What a job left is found and said, each with the command that ends it, and never
    signalled, whatever is or isn't proven of it (claude-2, on Codex's reviews of 608d6aa6 and
    c4ee578d: three rounds on proving whose a process is before signalling it). Left or
    unsure fails the job; one nothing ties to the job is said and doesn't. The job ran from 100
    to 200, in group 10, its first process started at 100."""

    def setUp(self):
        self.reap = load_reap()
        self.job = self.reap.Job(TOP, 100.0, 200.0, 10, (100, 0), [OWN], ME)

    def sweep(self, table, grace=0.3):
        never = AssertionError("the reaper sent a signal")
        with mock.patch("os.kill", side_effect=never), \
                mock.patch("os.killpg", side_effect=never):
            lines = self.reap.sweep(table, self.job, grace)
        self.assertEqual(table.sent, [], "the reaper sent a signal")
        return {(line[0], line[1]): line for line in lines}

    def said(self, line):
        return line[4]

    def test_a_leftover_in_the_jobs_group_is_said_with_its_command_never_signalled(self):
        lines = self.sweep(Table(self.reap, {20: proc(argv=[BUILT, "serve"])}))
        what, pid, started, cwd, said, command = lines[("left", 20)]
        self.assertEqual(command, ending(20, 150))
        self.assertIn("serve", said)
        self.assertEqual(started, time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(150)))

    def test_what_runs_under_a_leftover_is_one_line_and_in_its_command(self):
        table = Table(self.reap, {20: proc(), 21: proc(ppid=20, start=(151, 0)),
                                  22: proc(ppid=21, start=(152, 0), exe="/bin/sleep",
                                           argv=["sleep", "9"])})
        lines = self.sweep(table)
        self.assertEqual(list(lines), [("left", 20)])
        self.assertIn("sleep 9", self.said(lines[("left", 20)]))
        self.assertEqual(lines[("left", 20)][5],
                         "; ".join([ending(20, 150), ending(21, 151), ending(22, 152)]))

    def test_a_group_whose_number_is_another_process_now_is_unsure(self):
        table = Table(self.reap, {10: proc(pgid=10, start=(180, 0), exe="/bin/zsh"),
                                  20: proc(pgid=10, start=(190, 0))})
        lines = self.sweep(table)
        self.assertIn("another process's now", self.said(lines[("unsure", 20)]))

    def test_a_replacement_group_stays_unsure_when_its_leader_ends_between_looks(self):
        # Codex's c4ee578d review, 1: the first look sees 10 is another's; its leader then ends
        # and 20 is moved to launchd, so the second look can't tell. What the first saw stands.
        table = Table(self.reap, {10: proc(pgid=10, start=(180, 0), exe="/bin/zsh"),
                                  20: proc(pgid=10, start=(190, 0)),
                                  30: proc(pgid=77, cwd=OWN)})

        def leader_gone(t):
            del t.procs[10]
            t.procs[20]["ppid"] = 1
        table.on[("pids", 2)] = leader_gone
        lines = self.sweep(table)
        self.assertIn(("unsure", 20), lines)
        self.assertIn(("left", 30), lines)

    def test_one_that_joined_the_group_after_the_job_ended_is_unsure(self):
        lines = self.sweep(Table(self.reap, {20: proc(start=(250, 0))}))
        self.assertIn(("unsure", 20), lines)

    def test_one_started_after_the_job_ended_in_its_folder_isnt_the_jobs(self):
        # Codex's c4ee578d review, 3: the end bound held only for the group.
        lines = self.sweep(Table(self.reap, {20: proc(pgid=77, start=(250, 0), cwd=OWN)}))
        self.assertEqual(list(lines), [("unowned", 20)])

    def test_a_number_taken_while_it_was_read_is_unsure_with_no_command(self):
        table = Table(self.reap, {20: proc()})
        table.on[("exe", 20, 1)] = lambda t: t.procs.update(
            {20: proc(pgid=77, start=(300, 0), exe="/usr/bin/other")})
        # One look: a later one would find the job's gone, and nothing to say.
        lines = self.sweep(table, grace=0)
        self.assertIn("changed while it was read", self.said(lines[("unsure", 20)]))
        # Its number is another's: a kill would reach that one (claude-review of 99f7baec, 2).
        self.assertIsNone(lines[("unsure", 20)][5])

    def test_the_child_of_a_parent_replaced_meanwhile_isnt_the_jobs(self):
        table = Table(self.reap, {20: proc()})

        def replaced(t):
            t.procs[20] = proc(pgid=77, start=(300, 0), exe="/usr/bin/other")
            t.procs[21] = proc(ppid=20, pgid=77, start=(301, 0), exe=BUILT)
        table.on[("pids", 2)] = replaced
        lines = self.sweep(table)
        self.assertNotIn(("left", 21), lines)
        self.assertNotIn(("left", 20), lines)

    def test_a_child_is_the_jobs_through_its_parent_only_if_it_started_after_it(self):
        # Codex's c4ee578d review, 3: one that started at the same moment proves nothing.
        table = Table(self.reap, {20: proc(start=(160, 0)),
                                  21: proc(ppid=20, pgid=77, start=(160, 0))})
        lines = self.sweep(table)
        self.assertEqual(lines[("left", 20)][5], ending(20, 160))
        self.assertIn(("unowned", 21), lines)

    def test_naming_the_runs_folder_takes_a_whole_path_component(self):
        table = Table(self.reap, {
            20: proc(pgid=77, argv=[BUILT, "/work/copy" + OWN + "/file"]),
            21: proc(pgid=77, argv=[BUILT, OWN + "DEF/x"]),
            22: proc(pgid=77, argv=[BUILT, "session-host", OWN + "/cellix/sessions/a/1.sock"]),
            23: proc(pgid=77, cwd=OWN + "/project"),
            24: proc(pgid=77, argv=[BUILT, "relative" + OWN]),
        })
        lines = self.sweep(table)
        self.assertEqual(sorted(pid for what, pid in lines if what == "left"), [22, 23])
        for pid in (20, 21, 24):
            self.assertIn(("unowned", pid), lines)

    def test_only_a_private_folder_named_plainly_is_the_runs(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            private = os.path.join(d, "own")
            os.mkdir(private, 0o700)
            inner = os.path.join(private, "inner")
            os.mkdir(inner, 0o700)
            shared = os.path.join(d, "shared")
            os.mkdir(shared)
            os.chmod(shared, 0o755)
            link = os.path.join(d, "link")
            os.symlink(private, link)
            to_inner = os.path.join(d, "to-inner")
            os.symlink(inner, to_inner)
            me = os.getuid()
            # /tmp is /private/tmp here: both name it.
            self.assertEqual(self.reap.private_folder(private, me),
                             sorted({private, os.path.realpath(private)}))
            self.assertEqual(self.reap.private_folder(shared, me), [])
            self.assertEqual(self.reap.private_folder(link, me), [])
            # Codex's c4ee578d review, 2: through a link and up, or a link with a slash after.
            self.assertEqual(self.reap.private_folder(to_inner + "/..", me), [])
            self.assertEqual(self.reap.private_folder(link + "/", me), [])
            self.assertEqual(self.reap.private_folder("own", me), [])
            self.assertEqual(self.reap.private_folder(private, me + 1), [])

    def test_one_that_cant_be_read_is_unsure_with_no_command(self):
        table = Table(self.reap, {20: proc(), 21: proc()})
        table.failing.add(21)
        lines = self.sweep(table)
        self.assertEqual(lines[("left", 20)][5], ending(20, 150))
        self.assertIn("couldn't be read", self.said(lines[("unsure", 21)]))
        self.assertIsNone(lines[("unsure", 21)][5])

    def test_one_the_job_s_through_its_parent_stays_so_once_the_parent_ends(self):
        # Proven only through its parent, in a group of its own: the parent ending during grace
        # doesn't make it nobody's (claude-review of 99f7baec, 3).
        table = Table(self.reap, {20: proc(), 21: proc(ppid=20, pgid=77, start=(151, 0))})

        def parent_ends(t):
            del t.procs[20]
            t.procs[21]["ppid"] = 1
        table.on[("info", 20, 3)] = parent_ends
        lines = self.sweep(table)
        self.assertEqual(list(lines), [("left", 21)])

    def test_one_in_the_group_whose_program_wasnt_read_is_unsure(self):
        # Codex's c4ee578d review, 4: read the same twice, its program not at all, and gone
        # from what was said.
        lines = self.sweep(Table(self.reap, {20: proc(exe=None)}))
        self.assertIn(("unsure", 20), lines)

    def test_a_child_that_outlives_its_parent_during_grace_is_still_said(self):
        # Codex's c4ee578d review, 5: only the top was watched through grace.
        table = Table(self.reap, {20: proc(), 21: proc(ppid=20, start=(151, 0))})

        def parent_ends(t):
            del t.procs[20]
            t.procs[21]["ppid"] = 1
        table.on[("info", 20, 3)] = parent_ends
        lines = self.sweep(table)
        self.assertIn(("left", 21), lines)

    def test_a_peer_jobs_programs_are_said_as_its_with_no_command(self):
        # Another guarded job's tests run beside this one: theirs, still running, and not for
        # this job's reader to end (claude-review's guard recheck, N3).
        job = self.job._replace(peers=frozenset({30}))
        table = Table(self.reap, {40: proc(pgid=30), 41: proc(ppid=40, pgid=41, start=(151, 0)),
                                  20: proc()})
        lines = self.reap.sweep(table, job, 0.3)
        lines = {(line[0], line[1]): line for line in lines}
        self.assertEqual(set(lines), {("left", 20), ("peer", 40), ("peer", 41)})
        self.assertIsNone(lines[("peer", 40)][5])
        self.assertIsNone(lines[("peer", 41)][5])

    def test_one_unreadable_whose_program_isnt_built_here_isnt_the_jobs(self):
        # Another agent's process, caught as it started or ended, couldn't have its arguments
        # read: said as maybe the job's, it failed a job that passed. Its program was read, and
        # isn't one built here, so it's no leftover of the job's.
        table = Table(self.reap, {50: proc(pgid=77, exe="/usr/bin/other"), 51: proc()})
        # Another's, unreadable through the first look only, as one starting or ending is; one
        # built here that stays so is still said.
        table.on[("argv", 50, 1)] = lambda t: t.failing.add(50)
        table.on[("info", 50, 3)] = lambda t: t.failing.discard(50)
        table.on[("argv", 51, 1)] = lambda t: t.failing.add(51)
        lines = self.sweep(table)
        self.assertNotIn(("unsure", 50), lines)
        self.assertIn(("unsure", 51), lines)

    def test_one_whose_program_cant_be_read_in_a_folder_elsewhere_isnt_the_jobs(self):
        # Another job's broker, started during this one in its own run's folder, its program
        # removed as it ran: its program couldn't be read, so it was said as maybe this job's,
        # and a job that passed failed (claude-harness' verify of 129f0c39). Its folder is
        # elsewhere and nothing else ties it to the job: read whole, it would be no more than
        # unowned. One in the run's own folder, or in the job's group, still is unsure.
        table = Table(self.reap, {50: proc(pgid=77, cwd="/tmp/cxOTHER/work"),
                                  51: proc(pgid=78, cwd=OWN + "/work"),
                                  52: proc(cwd="/tmp/cxOTHER/work")})
        table.unreadable |= {("exe", 50), ("exe", 51), ("exe", 52)}
        lines = self.sweep(table)
        self.assertNotIn(("unsure", 50), lines)
        self.assertIn(("unsure", 51), lines)
        self.assertIn(("unsure", 52), lines)

    def test_one_of_which_nothing_could_be_read_outside_the_job_is_said_unread(self):
        # Claude Code's own processes, started by an agent's session as two lint jobs ran:
        # neither their program nor their folder could be read (errno 2), so each job said them
        # as maybe its own and failed with 70 (claude-surfaces, 2026-12-22). Outside the job's
        # group and under nothing proven the job's, nothing ties them to it: they're said as
        # unread, which fails nothing. One read as little in the job's group, or under one of
        # its own, still is unsure.
        table = Table(self.reap, {50: proc(pgid=77), 52: proc(),
                                  20: proc(), 21: proc(ppid=20, pgid=78, start=(151, 0))})
        for pid in (50, 52, 21):
            table.unreadable |= {("exe", pid), ("cwd", pid)}
        lines = self.sweep(table)
        self.assertIn(("unread", 50), lines)
        self.assertNotIn(("unsure", 50), lines)
        self.assertIn(("unsure", 52), lines)
        # Under its parent, which is the job's, it's said in what that one left running.
        self.assertNotIn(("unread", 21), lines)
        self.assertIn("(running: ?)", lines[("left", 20)][4])

    def test_one_unread_but_its_arguments_naming_the_runs_own_folder_is_unsure(self):
        # Its program and its folder unread, as one whose folder its test took away may be, it
        # was said as unread, which fails nothing, though its arguments name the run's own
        # folder (claude-desk's #107 verify). Its arguments are read, and tie it: unsure. One
        # whose arguments name nothing of the run's is unread as before.
        table = Table(self.reap, {50: proc(pgid=77, argv=[BUILT, "serve", OWN + "/s.sock"]),
                                  51: proc(pgid=78, argv=["/usr/bin/other", "/elsewhere"])})
        for pid in (50, 51):
            table.unreadable |= {("exe", pid), ("cwd", pid)}
        lines = self.sweep(table)
        self.assertIn(("unsure", 50), lines)
        self.assertIn(("unread", 51), lines)

    def test_one_caught_mid_exec_in_the_jobs_group_is_still_looked_for(self):
        # Its program read as the shell it was, its arguments not read as it became one built
        # here: in the job's group, it isn't passed over as another's (claude-review of
        # fb7c9285, 2).
        table = Table(self.reap, {60: proc(exe="/bin/sh")})
        table.on[("argv", 60, 1)] = lambda t: t.failing.add(60)

        def became(t):
            t.failing.discard(60)
            t.procs[60]["exe"] = BUILT
        table.on[("info", 60, 2)] = became
        lines = self.sweep(table)
        self.assertTrue(("left", 60) in lines or ("unsure", 60) in lines, lines)

    def test_one_that_ends_during_grace_isnt_said(self):
        table = Table(self.reap, {20: proc()})
        table.on[("info", 20, 3)] = lambda t: t.procs.pop(20)
        self.assertEqual(self.sweep(table), {})


if __name__ == "__main__":
    unittest.main()
