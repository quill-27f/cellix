"""The guard's prune of other worktrees' whole targets, while the disk is under a mark (#140).

One target per worktree cost 120 GB in an evening on 2026-12-23. sccache gives back only the
third-party builds, about 3 GB of a 22 GB target, so a target left idle goes whole, and a
worktree that comes back rebuilds it in about 400 s of CPU. A target goes only if it is Cargo's
(CACHEDIR.TAG), in a worktree of this repository other than the main checkout and the job's own,
left alone for a while, with no process running from it and no guarded job running or queued in
its worktree. The oldest goes first, and pruning stops once enough is free.

    python3 -IB harness/test_prune_targets.py
"""
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PRUNE = os.path.join(HERE, "prune_targets.py")
TAG = "Signature: 8a477f597d28d172789f06886806bc55\n"
HOUR = 3600


@unittest.skipUnless(sys.platform == "darwin", "the guard runs on the Mac")
class PruneTargets(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.main = os.path.realpath(os.path.join(self.dir.name, "main"))
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", self.main]
        subprocess.run(["git", "init", "-q", self.main], check=True)
        subprocess.run(git + ["commit", "-q", "--allow-empty", "-m", "a"], check=True)
        self.state = os.path.join(self.main, ".git", "cellix-guard")
        os.makedirs(os.path.join(self.state, "queue"))
        self.trees = {}
        for name in ("own", "old", "older", "fresh", "plain", "linked", "running", "locked",
                     "queued"):
            path = os.path.join(self.dir.name, name)
            subprocess.run(git + ["worktree", "add", "-q", "--detach", path], check=True)
            self.trees[name] = os.path.realpath(path)
        self.procs = []
        self.addCleanup(self.end_procs)

    def end_procs(self):
        for p in self.procs:
            p.kill()
            p.wait()

    def target(self, where, idle_hours, tag=True, mb=1):
        target = os.path.join(where, "target")
        deps = os.path.join(target, "debug", "deps")
        os.makedirs(deps)
        if tag:
            with open(os.path.join(target, "CACHEDIR.TAG"), "w") as f:
                f.write(TAG)
        with open(os.path.join(deps, "libx-0123456789abcdef.rlib"), "wb") as f:
            f.write(b"\0" * (mb << 20))
        when = time.time() - idle_hours * HOUR
        for root, dirs, files in os.walk(target):
            for n in dirs + files:
                os.utime(os.path.join(root, n), (when, when))
        os.utime(target, (when, when))
        return target

    def prune(self, need_mb=1000, path=None):
        env = dict(os.environ)
        if path:
            env["PATH"] = path + os.pathsep + env["PATH"]
        out = subprocess.run([sys.executable, "-I", PRUNE, "--state", self.state,
                              "--own", self.trees["own"], "--need-bytes", str(need_mb << 20),
                              "--idle-minutes", "180"], cwd=self.trees["own"], env=env,
                             capture_output=True, text=True, timeout=120)
        self.assertEqual(out.returncode, 0, out.stderr)
        return out.stdout.splitlines()

    def test_an_idle_targets_go_oldest_first_and_none_that_is_kept(self):
        older = self.target(self.trees["older"], 9)
        old = self.target(self.trees["old"], 5)
        kept = [
            # The main checkout's and the job's own worktree's, however idle.
            self.target(self.main, 30),
            self.target(self.trees["own"], 30),
            # One built into within the idle time.
            self.target(self.trees["fresh"], 1),
            # A folder named target that isn't Cargo's.
            self.target(self.trees["plain"], 30, tag=False),
        ]
        # One reached through a link, which would be a folder outside the worktree.
        elsewhere = tempfile.TemporaryDirectory()
        self.addCleanup(elsewhere.cleanup)
        self.target(elsewhere.name, 30)
        os.symlink(os.path.join(elsewhere.name, "target"),
                   os.path.join(self.trees["linked"], "target"))
        kept.append(os.path.join(elsewhere.name, "target"))
        # One a program built there still runs from.
        running = self.target(self.trees["running"], 30)
        program = os.path.join(running, "debug", "sleeper")
        shutil.copy("/bin/sleep", program)
        self.procs.append(subprocess.Popen([program, "60"]))
        kept.append(running)
        # One whose worktree a guarded job runs in now, and one whose worktree has a job queued.
        kept.append(self.target(self.trees["locked"], 30))
        lock = os.path.join(self.state, "lock")
        os.makedirs(lock)
        holder = subprocess.Popen(["sleep", "60"])
        self.procs.append(holder)
        with open(os.path.join(lock, "pid"), "w") as f:
            f.write(f"{holder.pid}\n")
        with open(os.path.join(lock, "top"), "w") as f:
            f.write(self.trees["locked"] + "\n")
        kept.append(self.target(self.trees["queued"], 30))
        waiter = subprocess.Popen(["sleep", "60"], cwd=self.trees["queued"])
        self.procs.append(waiter)
        began = subprocess.run(["ps", "-o", "lstart=", "-p", str(waiter.pid)], capture_output=True,
                               text=True, env={**os.environ, "TZ": "UTC", "LC_ALL": "C"}).stdout
        with open(os.path.join(self.state, "queue", f"{time.time():017.6f}-s1-{waiter.pid:07d}"),
                  "w") as f:
            f.write(began)

        said = self.prune()

        self.assertFalse(os.path.lexists(older))
        self.assertFalse(os.path.lexists(old))
        for path in kept:
            self.assertTrue(os.path.isdir(path), f"{path} went")
        self.assertEqual(len(said), 2, said)
        self.assertRegex(said[0], rf"^removed {older}: 1 MB, left alone 9 h$")
        self.assertRegex(said[1], rf"^removed {old}: 1 MB, left alone 5 h$")

    def test_pruning_stops_once_enough_is_free(self):
        older = self.target(self.trees["older"], 9, mb=3)
        old = self.target(self.trees["old"], 5, mb=3)
        said = self.prune(need_mb=2)
        self.assertFalse(os.path.lexists(older))
        self.assertTrue(os.path.isdir(old))
        self.assertEqual(len(said), 1, said)


    def test_nothing_goes_when_what_runs_cant_be_read(self):
        # claude-1's review: where ps or lsof failed or printed nothing, no process was found and
        # every idle target looked free. Unknown removes nothing, and says why.
        old = self.target(self.trees["old"], 9)
        for name, body in [("ps", "exit 1"), ("ps", "exit 0"), ("lsof", "exit 1"),
                           ("lsof", "exit 0")]:
            with self.subTest(f"{name}: {body}"):
                fakes = tempfile.TemporaryDirectory()
                self.addCleanup(fakes.cleanup)
                fake = os.path.join(fakes.name, name)
                with open(fake, "w") as f:
                    f.write(f"#!/bin/sh\n{body}\n")
                os.chmod(fake, 0o755)
                said = self.prune(path=fakes.name)
                self.assertTrue(os.path.isdir(old), "it went with what runs unknown")
                self.assertEqual(len(said), 1, said)
                self.assertRegex(said[0], rf"^nothing removed: what runs couldn't be read \({name}")

if __name__ == "__main__":
    unittest.main()
