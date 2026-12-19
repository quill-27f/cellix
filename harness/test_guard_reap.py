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
                if reap.check(system, pid, proc, exe) == "same":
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
        return subprocess.run([guard, "--label", "reaptest", "--", "sh", "-c", job],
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
    the nth listing. A process that obeys
    ends on TERM; one in `failing` can't be read."""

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
        if pid not in self.procs:
            raise ProcessLookupError
        if self.procs[pid].get("obeys", True) or sig == signal.SIGKILL:
            del self.procs[pid]


def proc(ppid=1, pgid=10, start=(150, 0), exe=BUILT, **more):
    return {"ppid": ppid, "pgid": pgid, "start": start, "exe": exe, **more}


class Proof(unittest.TestCase):
    """A process is signalled only once proven the job's, at the moment it's signalled, and
    only while it's still that process; what can't be told is said, not signalled (Codex's
    reaper review). The job ran from 100 to 200, in group 10, its first process started at
    100."""

    def setUp(self):
        self.reap = load_reap()
        self.job = self.reap.Job(TOP, 100.0, 200.0, 10, (100, 0), [OWN], ME)

    def sweep(self, table, grace=0.3):
        return {(what, pid): said for what, pid, _, said in
                self.reap.sweep(table, self.job, grace, settle=0.3)}

    def test_a_leftover_in_the_jobs_group_is_ended(self):
        table = Table(self.reap, {20: proc()})
        lines = self.sweep(table)
        self.assertEqual(table.sent, [(20, signal.SIGTERM)])
        self.assertIn(("ended", 20), lines)

    def test_a_group_whose_number_is_another_process_now_proves_nothing(self):
        # The job's first process ended; its number went to another that leads a group of
        # its own, and a program built here is in it.
        table = Table(self.reap, {10: proc(pgid=10, start=(180, 0), exe="/bin/zsh"),
                                  20: proc(pgid=10, start=(190, 0))})
        lines = self.sweep(table)
        self.assertEqual(table.sent, [])
        self.assertIn("another process's now", lines[("unsure", 20)])

    def test_one_that_joined_the_group_after_the_job_ended_isnt_proven_by_it(self):
        table = Table(self.reap, {20: proc(start=(250, 0))})
        lines = self.sweep(table)
        self.assertEqual(table.sent, [])
        self.assertIn(("unsure", 20), lines)

    def test_a_number_taken_while_it_was_read_proves_nothing(self):
        # Read as the job's, then its number is another's before it's read again.
        table = Table(self.reap, {20: proc()})
        table.on[("exe", 20, 1)] = lambda t: t.procs.update(
            {20: proc(pgid=77, start=(300, 0), exe="/usr/bin/other")})
        lines = self.sweep(table)
        self.assertEqual(table.sent, [])
        self.assertIn("changed while it was read", lines[("unsure", 20)])

    def test_the_child_of_a_parent_replaced_meanwhile_is_left_alone(self):
        # A is the job's and outlives its time to end; just before the look that decides what's
        # signalled, its number goes to B, which starts C, built here. Neither is signalled.
        table = Table(self.reap, {20: proc(obeys=False)})

        def replaced(t):
            t.procs[20] = proc(pgid=77, start=(300, 0), exe="/usr/bin/other")
            t.procs[21] = proc(ppid=20, pgid=77, start=(301, 0), exe=BUILT)
        table.on[("pids", 2)] = replaced
        self.sweep(table)
        self.assertEqual(table.sent, [])

    def test_a_childs_parent_must_be_older_than_it(self):
        # A child named by a parent that started after it is another's: the number was reused.
        table = Table(self.reap, {20: proc(start=(160, 0)),
                                  21: proc(ppid=20, pgid=77, start=(155, 0), exe="/bin/sleep")})
        table.procs[20]["obeys"] = True
        self.sweep(table)
        self.assertNotIn(21, [pid for pid, _ in table.sent])

    def test_naming_the_runs_folder_takes_a_whole_path_component(self):
        table = Table(self.reap, {
            20: proc(pgid=77, argv=[BUILT, "/work/copy" + OWN + "/file"]),
            21: proc(pgid=77, argv=[BUILT, OWN + "DEF/x"]),
            22: proc(pgid=77, argv=[BUILT, "session-host", OWN + "/cellix/sessions/a/1.sock"]),
            23: proc(pgid=77, cwd=OWN + "/project"),
            24: proc(pgid=77, argv=[BUILT, "relative" + OWN]),
        })
        lines = self.sweep(table)
        self.assertEqual(sorted(pid for pid, _ in table.sent), [22, 23])
        for pid in (20, 21, 24):
            self.assertIn(("unowned", pid), lines)

    def test_only_a_private_folder_given_in_full_is_the_runs(self):
        with tempfile.TemporaryDirectory() as d:
            private = os.path.join(d, "own")
            os.mkdir(private, 0o700)
            shared = os.path.join(d, "shared")
            os.mkdir(shared)
            os.chmod(shared, 0o755)
            link = os.path.join(d, "link")
            os.symlink(private, link)
            me = os.getuid()
            self.assertTrue(self.reap.private_folder(private, me))
            self.assertEqual(self.reap.private_folder(shared, me), [])
            self.assertEqual(self.reap.private_folder(link, me), [])
            self.assertEqual(self.reap.private_folder("own", me), [])
            self.assertEqual(self.reap.private_folder(private, me + 1), [])

    def test_one_that_cant_be_read_is_said_and_never_signalled(self):
        table = Table(self.reap, {20: proc(), 21: proc()})
        table.failing.add(21)
        lines = self.sweep(table)
        self.assertEqual(table.sent, [(20, signal.SIGTERM)])
        self.assertIn("couldn't be read", lines[("unsure", 21)])

    def test_a_read_that_fails_before_term_stops_the_signal(self):
        table = Table(self.reap, {20: proc(obeys=False)})

        def fails_after_the_look(t):
            # Read once more in the look itself, then the check before TERM fails.
            n = t.reads.get(("exe", 20), 0)
            t.on[("exe", 20, n + 2)] = lambda t: t.failing.add(20)
        table.on[("pids", 2)] = fails_after_the_look
        lines = self.sweep(table)
        self.assertEqual(table.sent, [])
        self.assertIn(("unsure", 20), lines)

    def test_one_that_cant_be_read_after_term_isnt_killed_or_said_ended(self):
        table = Table(self.reap, {20: proc(obeys=False)})
        real_kill = table.kill

        def kill(pid, sig):
            real_kill(pid, sig)
            table.failing.add(pid)
        table.kill = kill
        lines = self.sweep(table)
        self.assertEqual(table.sent, [(20, signal.SIGTERM)])
        self.assertIn(("unsure", 20), lines)

    def test_a_number_given_to_another_before_kill_is_not_signalled(self):
        table = Table(self.reap, {20: proc(obeys=False)})
        real_kill = table.kill

        def kill(pid, sig):
            real_kill(pid, sig)
            table.procs[pid] = proc(pgid=77, start=(400, 0), exe="/bin/zsh")
        table.kill = kill
        lines = self.sweep(table)
        self.assertEqual(table.sent, [(20, signal.SIGTERM)])
        self.assertIn(("ended", 20), lines)

    def test_each_process_is_signalled_once_and_listed_once(self):
        # A host under a host: one line, each asked once.
        table = Table(self.reap, {20: proc(), 21: proc(ppid=20, start=(151, 0)),
                                  22: proc(ppid=21, start=(152, 0), exe="/bin/sleep",
                                           argv=["sleep", "9"])})
        lines = self.sweep(table)
        self.assertEqual(sorted(table.sent), [(20, signal.SIGTERM), (21, signal.SIGTERM),
                                              (22, signal.SIGTERM)])
        self.assertEqual([k for k in lines if k[1] != 20], [])
        self.assertIn("sleep 9", lines[("ended", 20)])


if __name__ == "__main__":
    unittest.main()
