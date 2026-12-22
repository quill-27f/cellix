"""The guard gives every job one compile cache shared by all worktrees (to-do #140).

Eleven worktrees each compiled the same crates in their own target/ (a cold one cost about
740 s of CPU, against about 400 with the shared cache warm, measured 2026-12-21). The guard
points a job's rustc at sccache when it's installed, with the cache beside guard.log in the
common git dir, started by the guard before the job so no daemon is born inside it (the
reaper would list it as left running). Without sccache, or with CELLIX_SCCACHE=off, jobs run
as before and the guard says so once.
"""
import os
import stat
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
GUARD = os.path.join(HERE, "guard.sh")
QUIET = os.path.join(HERE, "guard-fakes")
# The real system's tools only: where Homebrew keeps a real sccache is not on it.
SYSTEM = "/usr/bin:/bin:/usr/sbin:/sbin"


@unittest.skipUnless(sys.platform == "darwin", "the guard's probes are macOS only")
class Sccache(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = os.path.realpath(self.dir.name)
        subprocess.run(["git", "init", "-q", self.root], check=True)
        self.calls = os.path.join(self.root, "calls")
        self.fakes = os.path.join(self.root, "bin")
        os.makedirs(self.fakes)

    def tearDown(self):
        # What a fake server left (the "stuck" mode, a stranger's listener) is ended here.
        for name in ("server", "strangers"):
            path = os.path.join(self.root, name)
            if os.path.exists(path):
                with open(path) as f:
                    for pid in f.read().split()[:1] if name == "server" else f.read().split():
                        subprocess.run(["kill", pid], stderr=subprocess.DEVNULL)
        self.dir.cleanup()

    def fake_sccache(self, mode="works"):
        """An sccache that acts as the real 0.22 does (checked by claude-harness on 2026-12-21):
        with SCCACHE_NO_DAEMON the client forks the server off and exits, the server a new
        process with its parent gone and the caller's process group, listening on
        SCCACHE_SERVER_PORT; --show-stats exits 0 with no server at all. mode: "works";
        "never" (no server comes up); "busy-once" (the first start finds its port taken, by
        a listener of another group); "stuck" (--stop-server leaves the server)."""
        path = os.path.join(self.fakes, "sccache")
        pidfile = os.path.join(self.root, "server")
        server = os.path.join(self.fakes, "fake-server.py")
        with open(server, "w") as f:
            f.write(f"""import os, socket, sys, time
s = socket.socket()
s.bind(("127.0.0.1", int(sys.argv[1])))
s.listen(5)
with open("{pidfile}", "w") as f:
    f.write(f"{{os.getpid()}} {{os.getpgrp()}}")
time.sleep(300)
""")
        with open(path, "w") as f:
            f.write(f"""#!/bin/sh
echo "sccache $* port=$SCCACHE_SERVER_PORT idle=$SCCACHE_IDLE_TIMEOUT nodaemon=$SCCACHE_NO_DAEMON" >> "{self.calls}"
case "$1" in
  --start-server)
    case "{mode}" in never) exit 0 ;; esac
    if [ "{mode}" = busy-once ] && [ ! -e "{self.root}/busy" ]; then
      : > "{self.root}/busy"
      # Another job's server: a listener of a group of its own (what a port taken between the
      # pick and the bind looks like).
      python3 -I -c 'import os, socket, sys, time
os.setsid()
s = socket.socket()
s.bind(("127.0.0.1", int(sys.argv[1])))
s.listen(5)
time.sleep(300)' "$SCCACHE_SERVER_PORT" > /dev/null 2>&1 < /dev/null &
      echo $! >> "{self.root}/strangers"
      exit 0
    fi
    ( python3 -I "{server}" "$SCCACHE_SERVER_PORT" ${{CELLIX_FAKE_RSS_MARK:-}} > /dev/null 2>&1 < /dev/null & )
    exit 0 ;;
  --show-stats) exit 0 ;;
  --stop-server)
    [ -e "{pidfile}" ] || exit 0
    echo "server-pgid=$(cut -d' ' -f2 "{pidfile}")" >> "{self.calls}"
    [ "{mode}" = stuck ] || {{ kill $(cut -d' ' -f1 "{pidfile}") 2>/dev/null; rm -f "{pidfile}"; }} ;;
esac
""")
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)

    def run_guard(self, *, args=(), job_words=None, **extra):
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("CELLIX_GUARD") and k not in ("CI", "RUSTC_WRAPPER")
               and not k.startswith("SCCACHE") and k != "CELLIX_SCCACHE"}
        env.update(CELLIX_GUARD_PRUNE_GB="0", CELLIX_GUARD_WAIT="60")
        env["PATH"] = os.pathsep.join([QUIET, self.fakes, SYSTEM])
        env.update(extra)
        job = ('echo "wrapper=${RUSTC_WRAPPER:-} dir=${SCCACHE_DIR:-} size=${SCCACHE_CACHE_SIZE:-}'
               f' idle=${{SCCACHE_IDLE_TIMEOUT:-}} pgid=$(ps -o pgid= -p $$ | tr -d " ")" >> "{self.calls}" # cargo')
        return subprocess.run(
            ["bash", GUARD, *args, "--label", "t", "--", "sh", "-c", job_words or job],
            cwd=self.root, env=env, capture_output=True, text=True, timeout=120)

    def lines(self):
        if not os.path.exists(self.calls):
            return []
        with open(self.calls) as f:
            return f.read().splitlines()

    def job_line(self):
        return [l for l in self.lines() if l.startswith("wrapper=")][-1]

    def test_a_job_compiles_through_one_cache_in_the_common_git_dir(self):
        self.fake_sccache()
        done = self.run_guard()
        self.assertEqual(done.returncode, 0, done.stderr)
        cache = os.path.join(self.root, ".git", "cellix-guard", "sccache")
        self.assertTrue(
            self.job_line().startswith(f"wrapper=sccache dir={cache} size=3G idle= pgid="), self.lines())

    def test_the_jobs_own_server_runs_in_its_group_and_is_gone_with_it(self):
        # A server started by the guard outside the job would run the compiles outside the
        # budget it counts, and a stop would leave them running (claude-harness's review).
        self.fake_sccache()
        done = self.run_guard()
        self.assertEqual(done.returncode, 0, done.stderr)
        job_group = self.job_line().rsplit("pgid=", 1)[1]
        # The server's record was removed by --stop-server; its call says where it was.
        starts = [l for l in self.lines() if l.startswith("sccache --start-server")]
        self.assertEqual(len(starts), 1, self.lines())
        self.assertRegex(starts[0], r"port=\d+ idle=0 nodaemon=1")
        # Idle never ends the server only where the guard starts it: the job's own compiles
        # that find no server would start a daemon, and that one must idle out.
        self.assertIn(" idle= ", self.job_line())
        self.assertIn("sccache --stop-server", " ".join(self.lines()))
        self.assertFalse(os.path.exists(os.path.join(self.root, "server")))
        self.assertIn(f"server-pgid={job_group}", self.lines())

    def test_a_server_over_the_budget_stops_the_job_and_ends_with_it(self):
        # The real sccache's server forks itself off and its client exits: it runs on in the
        # job's group under launchd, with every rustc it starts, so the budget counts it by the
        # group, not by who its parent was (claude-harness's review; its fake `ps` says the
        # server is resident at 400 MB under a 200 MB budget).
        self.fake_sccache()
        mark = f"sccache-server-{os.getpid()}"
        rss = os.path.join(QUIET, "rss")
        done = self.run_guard(
            args=("--mem-mb", "200"),
            job_words=f'sleep 30; echo "wrapper=$RUSTC_WRAPPER" >> "{self.calls}" # cargo',
            CELLIX_FAKE_RSS_MARK=mark, CELLIX_FAKE_RSS_KB=str(400 << 10),
            PATH=os.pathsep.join([rss, QUIET, self.fakes, SYSTEM]))
        self.assertEqual(done.returncode, 137, done.stderr)
        self.assertIn("over memory budget", done.stderr)
        # The group's stop ended the server: nothing listens where it did.
        port = [l for l in self.lines() if l.startswith("sccache --start-server")][0].split()[2]
        self.assertEqual(subprocess.run(["lsof", "-nP", f"-iTCP:{port[5:]}", "-sTCP:LISTEN", "-t"],
                                        capture_output=True, text=True).stdout.strip(), "")

    def test_a_server_that_never_comes_up_leaves_the_job_building_without_the_cache(self):
        # --show-stats says yes with no server (claude-harness), so the port is what's looked at.
        self.fake_sccache("never")
        done = self.run_guard(CELLIX_SCCACHE_WAIT="1")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertTrue(self.job_line().startswith("wrapper= "), self.lines())

    def test_a_port_another_job_took_is_not_taken_for_this_jobs_server(self):
        self.fake_sccache("busy-once")
        done = self.run_guard()
        self.assertEqual(done.returncode, 0, done.stderr)
        starts = [l for l in self.lines() if l.startswith("sccache --start-server")]
        self.assertEqual(len(starts), 2, self.lines())
        self.assertNotEqual(starts[0].split()[2], starts[1].split()[2])
        self.assertTrue(self.job_line().startswith("wrapper=sccache "), self.lines())
        self.assertIn(f"server-pgid={self.job_line().rsplit('pgid=', 1)[1]}", self.lines())

    def test_a_server_that_outlives_the_job_is_said_so(self):
        self.fake_sccache("stuck")
        done = self.run_guard()
        self.assertIn("still listening", done.stderr)

    def test_the_nextest_runner_compiles_through_the_cache_too(self):
        # Its command line has no "cargo" in it, but it runs one.
        self.fake_sccache()
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("CELLIX_GUARD", "SCCACHE")) and k not in ("CI", "RUSTC_WRAPPER")}
        env.update(CELLIX_GUARD_PRUNE_GB="0", PATH=os.pathsep.join([QUIET, self.fakes, SYSTEM]))
        job = f'echo "wrapper=${{RUSTC_WRAPPER:-}}" >> "{self.calls}" # harness/nextest-run.py'
        done = subprocess.run(["bash", GUARD, "--label", "t", "--", "sh", "-c", job],
                              cwd=self.root, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("wrapper=sccache", self.lines())

    def test_a_job_that_does_not_compile_has_no_server(self):
        self.fake_sccache()
        env = {k: v for k, v in os.environ.items() if not k.startswith("CELLIX_GUARD")}
        env.update(CELLIX_GUARD_PRUNE_GB="0", PATH=os.pathsep.join([QUIET, self.fakes, SYSTEM]))
        done = subprocess.run(["bash", GUARD, "--label", "t", "--", "sh", "-c", "true"],
                              cwd=self.root, env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.lines(), [])

    def test_without_sccache_a_job_runs_as_before_and_the_guard_says_so_once(self):
        first = self.run_guard()
        self.assertEqual(first.returncode, 0, first.stderr)
        self.assertEqual(self.lines(), ["wrapper= dir= size= idle= pgid=" + self.lines()[0].rsplit("pgid=", 1)[1]])
        self.assertIn("no shared compile cache", first.stderr)
        second = self.run_guard()
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertNotIn("no shared compile cache", second.stderr)

    def test_the_person_can_turn_it_off_and_keep_their_own_wrapper(self):
        self.fake_sccache()
        off = self.run_guard(CELLIX_SCCACHE="off")
        self.assertEqual(off.returncode, 0, off.stderr)
        self.assertEqual(self.lines(), ["wrapper= dir= size= idle= pgid=" + self.lines()[0].rsplit("pgid=", 1)[1]])
        os.remove(self.calls)
        own = self.run_guard(RUSTC_WRAPPER="/usr/bin/env")
        self.assertEqual(own.returncode, 0, own.stderr)
        self.assertEqual(self.lines(), ["wrapper=/usr/bin/env dir= size= idle= pgid=" + self.lines()[0].rsplit("pgid=", 1)[1]])


if __name__ == "__main__":
    unittest.main()
