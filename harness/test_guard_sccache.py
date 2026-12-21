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
        self.dir.cleanup()

    def fake_sccache(self):
        """An sccache that records how it was called. As a server (SCCACHE_NO_DAEMON) it stays
        in the foreground and notes its pid and process group; --show-stats succeeds while it
        is up; --stop-server ends it."""
        path = os.path.join(self.fakes, "sccache")
        pidfile = os.path.join(self.root, "server")
        with open(path, "w") as f:
            f.write(f"""#!/bin/sh
echo "sccache $* port=$SCCACHE_SERVER_PORT idle=$SCCACHE_IDLE_TIMEOUT" >> "{self.calls}"
case "$1" in
  --start-server)
    echo "$$ $(ps -o pgid= -p $$ | tr -d ' ')" > "{pidfile}"
    exec sleep 300 ;;
  --show-stats) [ -e "{pidfile}" ] ;;
  --stop-server)
    echo "server-pgid=$(cut -d' ' -f2 "{pidfile}")" >> "{self.calls}"
    kill $(cut -d' ' -f1 "{pidfile}") 2>/dev/null; rm -f "{pidfile}" ;;
esac
""")
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)

    def run_guard(self, **extra):
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("CELLIX_GUARD") and k not in ("CI", "RUSTC_WRAPPER")
               and not k.startswith("SCCACHE") and k != "CELLIX_SCCACHE"}
        env.update(CELLIX_GUARD_PRUNE_GB="0", CELLIX_GUARD_WAIT="60")
        env["PATH"] = os.pathsep.join([QUIET, self.fakes, SYSTEM])
        env.update(extra)
        job = ('echo "wrapper=${RUSTC_WRAPPER:-} dir=${SCCACHE_DIR:-} size=${SCCACHE_CACHE_SIZE:-}'
               f' pgid=$(ps -o pgid= -p $$ | tr -d " ")" >> "{self.calls}" # cargo')
        return subprocess.run(
            ["bash", GUARD, "--label", "t", "--", "sh", "-c", job],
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
            self.job_line().startswith(f"wrapper=sccache dir={cache} size=3G pgid="), self.lines())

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
        self.assertRegex(starts[0], r"port=\d+ idle=0")
        self.assertIn("sccache --stop-server", " ".join(self.lines()))
        self.assertFalse(os.path.exists(os.path.join(self.root, "server")))
        self.assertIn(f"server-pgid={job_group}", self.lines())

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
        self.assertEqual(self.lines(), ["wrapper= dir= size= pgid=" + self.lines()[0].rsplit("pgid=", 1)[1]])
        self.assertIn("no shared compile cache", first.stderr)
        second = self.run_guard()
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertNotIn("no shared compile cache", second.stderr)

    def test_the_person_can_turn_it_off_and_keep_their_own_wrapper(self):
        self.fake_sccache()
        off = self.run_guard(CELLIX_SCCACHE="off")
        self.assertEqual(off.returncode, 0, off.stderr)
        self.assertEqual(self.lines(), ["wrapper= dir= size= pgid=" + self.lines()[0].rsplit("pgid=", 1)[1]])
        os.remove(self.calls)
        own = self.run_guard(RUSTC_WRAPPER="/usr/bin/env")
        self.assertEqual(own.returncode, 0, own.stderr)
        self.assertEqual(self.lines(), ["wrapper=/usr/bin/env dir= size= pgid=" + self.lines()[0].rsplit("pgid=", 1)[1]])


if __name__ == "__main__":
    unittest.main()
