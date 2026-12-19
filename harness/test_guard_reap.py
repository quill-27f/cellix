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

    def guard(self, script, grace="3", timeout=300, path=None, own=None, guard=GUARD):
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
        """The command the log gives to end what's left with pid at its top."""
        found = re.findall(rf"left running: pid {pid} started [^\n]*? \(end it with: ([^)]*)\)",
                           self.logged())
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
        self.assertEqual(command, f"kill {pid}")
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
        self.assertEqual(self.end_command(pid), f"kill {pid} {children[0]}")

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
            self.assertIn(f"session-host {socket}\n", self.logged())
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
        self.assertIn(f"session-host {sockets[0]} (started by test tests::behind_a_pipe)\n", logged)
        self.assertIn(f"session-host {sockets[1]}\n", logged)
        self.assertEqual(len(running(f"^{host} session-host")), 2, "a leftover was signalled")

    def test_a_program_started_apart_during_the_job_is_left_alone_and_said(self):
        # Started by hand from this worktree while a job ran, as a person's own Cellix or a peer
        # job is: built here and started after the job, but not the job's, so not ended
        # (Codex's batch 7 review, 2).
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": "1", "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env.pop("CI", None)
        env.pop("CELLIX_GUARD_OWN", None)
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
            self.assertRegex(logged, rf"left running: pid \d+ [^\n]*: {host} session-host {mine}\n")
            self.assertRegex(logged,
                             rf"running, not this job's: pid \d+ [^\n]*: {host} session-host {other}\n")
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
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": "1", "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env.pop("CI", None)
        env.pop("CELLIX_GUARD_OWN", None)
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
        env = {**os.environ, "CELLIX_GUARD_REAP_GRACE": "1", "CELLIX_GUARD_WAIT": "120",
               "CELLIX_GUARD_SLOTS": "1"}
        env.pop("CI", None)
        env.pop("CELLIX_GUARD_OWN", None)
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


ME = 501
TOP = "/w"
BUILT = "/w/target/debug/cellix"
OWN = "/tmp/cxc.ABC"


class Table:
    """A process table the reaper reads as it would the system's, with what happens between
    reads: `on[(read, pid, n)]` runs before the nth such read of pid, `on[("pids", n)]` before
    the nth listing. One in `failing` can't be read. A signal, should anything send one, is
    only recorded."""

    def __init__(self, reap, procs):
        self.reap = reap
        self.procs = {pid: dict(p) for pid, p in procs.items()}
        self.on, self.reads, self.failing, self.sent = {}, {}, set(), []

    def _read(self, what, pid):
        n = self.reads[(what, pid)] = self.reads.get((what, pid), 0) + 1
        hook = self.on.pop((what, pid, n), None)
        if hook:
            hook(self)
        if pid in self.failing:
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
        self.assertEqual(command, "kill 20")
        self.assertIn("serve", said)
        self.assertEqual(started, time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(150)))

    def test_what_runs_under_a_leftover_is_one_line_and_in_its_command(self):
        table = Table(self.reap, {20: proc(), 21: proc(ppid=20, start=(151, 0)),
                                  22: proc(ppid=21, start=(152, 0), exe="/bin/sleep",
                                           argv=["sleep", "9"])})
        lines = self.sweep(table)
        self.assertEqual(list(lines), [("left", 20)])
        self.assertIn("sleep 9", self.said(lines[("left", 20)]))
        self.assertEqual(lines[("left", 20)][5], "kill 20 21 22")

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
        self.assertEqual(lines[("left", 20)][5], "kill 20")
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
        self.assertEqual(lines[("left", 20)][5], "kill 20")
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

    def test_one_that_ends_during_grace_isnt_said(self):
        table = Table(self.reap, {20: proc()})
        table.on[("info", 20, 3)] = lambda t: t.procs.pop(20)
        self.assertEqual(self.sweep(table), {})


if __name__ == "__main__":
    unittest.main()
