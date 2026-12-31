"""The guard hands the first slot to heavy runs in the order they came.

On 2026-12-17 heavy runs (CELLIX_GUARD_SLOTS=1) waited over an hour: jobs allowed beside
another retried as often and moved into the first slot the moment it freed.
"""
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
GUARD = os.path.join(HERE, "guard.sh")
QUIET = os.path.join(HERE, "guard-fakes")


@unittest.skipUnless(sys.platform == "darwin", "the guard's probes are macOS only")
class Queue(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = self.dir.name
        subprocess.run(["git", "init", "-q", self.root], check=True)
        self.order = os.path.join(self.root, "order")
        self.jobs = []
        # The guard under test sees a quiet machine (harness/guard-fakes): plenty of memory and
        # disk free, normal pressure and no load, so its queue is tested and not the real
        # machine's state. Other jobs beside it once held memory under the second slot's 30%
        # and the first job never got in; on 2026-12-20 the real disk's 19 GB, under the
        # guard's 20 GB floor, held 12 of these tests until they failed.

    def tearDown(self):
        for job in self.jobs:
            if job.poll() is None:
                job.kill()
            job.wait()
        self.dir.cleanup()

    def start(self, name, slots, seconds, slot_load="1000", **extra):
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("CELLIX_GUARD") and k != "CI"}
        # Pruning only where a test asks for it.
        env["CELLIX_SCCACHE"] = "off"  # no real server from a fake repo (claude-harness)
        env.update(CELLIX_GUARD_SLOTS=str(slots), CELLIX_GUARD_WAIT="120",
                   CELLIX_GUARD_SLOT_LOAD=slot_load, CELLIX_GUARD_PRUNE_GB="0")
        env["PATH"] = QUIET + os.pathsep + env.get("PATH", "")
        env.update(extra)
        job = subprocess.Popen(
            ["bash", GUARD, "--label", name, "--",
             "sh", "-c", f'echo {name} >> "$0"; sleep {seconds}', self.order],
            cwd=self.root, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.jobs.append(job)
        return job

    def started(self):
        try:
            with open(self.order) as f:
                return f.read().split()
        except FileNotFoundError:
            return []

    def until_started(self, name, within=30):
        deadline = time.monotonic() + within
        while name not in self.started():
            self.assertLess(time.monotonic(), deadline, f"{name} never started: {self.started()}")
            time.sleep(0.1)

    # A series of parts, as `harness/x check` runs them, holding the slot from one to the next:
    # each part queued again and other worktrees' jobs went in between, so verify's 15 minutes of
    # work took 40 on 2026-12-23 (#140). The parts still each have their own limits and checks.
    def series(self, body, name="series", **extra):
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("CELLIX_GUARD") and k != "CI"}
        env["CELLIX_SCCACHE"] = "off"
        env.update(CELLIX_GUARD_SLOTS="1", CELLIX_GUARD_WAIT="120", CELLIX_GUARD_PRUNE_GB="0")
        env["PATH"] = QUIET + os.pathsep + env.get("PATH", "")
        env.update(extra)
        script = os.path.join(self.root, f"{name}.sh")
        with open(script, "w") as f:
            f.write(f"""G="bash {GUARD}"; O={self.order}
part() {{ $G --label "$1" -- sh -c 'echo "$1" >> "$0"; sleep "$2"' "$O" "$1" "${{2:-0}}"; }}
held=$($G --label {name} --hold $$) || exit 75
echo "$held" > {self.root}/held
export CELLIX_GUARD_HELD=$held
{body}
""")
        job = subprocess.Popen(["bash", script], cwd=self.root, env=env, start_new_session=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.jobs.append(job)
        return job

    def logged(self):
        log = os.path.join(self.root, ".git", "cellix-guard", "guard.log")
        return open(log).read() if os.path.exists(log) else ""

    def test_a_held_slot_runs_the_parts_one_after_another_and_others_wait_for_its_release(self):
        holder = self.series("part part1 1\necho between >> $O; sleep 3\npart part2\n"
                             "$G --release \"$held\"\necho released >> $O; sleep 30")
        self.until_started("part1")
        self.start("outsider", 1, 0)
        self.until_started("between")
        # Between parts the slot is still the series', and the part's group isn't left in it
        # for a peer's look to take as a running job's.
        with open(os.path.join(self.root, "held")) as f:
            held = f.read().strip()
        with open(os.path.join(held, "pid")) as f:
            self.assertEqual(int(f.read()), holder.pid)
        self.assertFalse(os.path.exists(os.path.join(held, "group")))
        self.until_started("outsider", within=30)
        order = self.started()
        self.assertEqual(order[:4], ["part1", "between", "part2", "released"], order)
        self.assertIn("outsider", order[4:], order)
        self.assertIsNone(holder.poll(), "the slot went only when the series ended, not at its release")
        log = self.logged()
        self.assertRegex(log, r"\tseries\t\S+\tholding the first slot between its parts for pid "
                              rf"{holder.pid}")
        self.assertRegex(log, r"\toutsider\t\S+\twaiting: the first slot is held by series in \S+ "
                              rf"between its parts \(pid {holder.pid}, since ")
        self.assertRegex(log, r"\tseries\t\S+\tlet the first slot go")

    def test_a_held_slot_goes_at_once_when_a_part_fails_and_the_series_ends(self):
        self.series("part part1 1\nsh -c 'exit 3' || exit 3\nsleep 60")
        self.until_started("part1")
        self.start("outsider", 1, 0)
        self.until_started("outsider", within=15)

    def test_a_held_slot_goes_with_a_series_that_dies(self):
        holder = self.series("part part1 1\necho between >> $O; sleep 60")
        self.until_started("between")
        self.start("outsider", 1, 0)
        time.sleep(3)
        self.assertNotIn("outsider", self.started(), "it went in while the slot was held")
        os.killpg(holder.pid, signal.SIGKILL)
        self.until_started("outsider", within=15)

    def test_a_job_outside_the_series_named_its_hold_still_waits(self):
        # The hold is lent only to what the series runs: a job given its folder in a leaked
        # environment, not under the series, waits as any other.
        self.series("echo between >> $O; sleep 6")
        self.until_started("between")
        with open(os.path.join(self.root, "held")) as f:
            held = f.read().strip()
        self.start("stranger", 1, 0, CELLIX_GUARD_HELD=held)
        time.sleep(3)
        self.assertNotIn("stranger", self.started(), "a job outside the series used its hold")
        self.until_started("stranger", within=30)

    def test_a_part_under_the_hold_still_waits_for_memory(self):
        # The checks each part had stay between parts: only the queue is skipped.
        low = os.path.join(self.root, "low")
        os.makedirs(low)
        with open(os.path.join(low, "memory_pressure"), "w") as f:
            f.write("#!/bin/sh\necho 'System-wide memory free percentage: 5%'\n")
        os.chmod(os.path.join(low, "memory_pressure"), 0o755)
        holder = self.series(f"PATH={low}:$PATH CELLIX_GUARD_WAIT=2 part part1\n"
                             "echo \"code $?\" >> $O")
        holder.wait(timeout=60)
        self.assertEqual(self.started(), ["code", "75"])
        self.assertRegex(self.logged(), r"\tpart1\t\S+\twaiting: memory free 5%")


    def test_a_heavy_run_takes_the_first_slot_before_later_jobs_beside_another(self):
        self.start("first", 2, 3)
        self.until_started("first")
        self.start("beside", 2, 40)
        self.until_started("beside")
        self.start("heavy", 1, 1)
        lights = [f"light{i}" for i in range(4)]
        for name in lights:
            time.sleep(0.5)
            self.start(name, 2, 1)
        for name in ["heavy"] + lights:
            self.until_started(name, within=60)
        order = self.started()
        for name in lights:
            self.assertLess(order.index("heavy"), order.index(name), order)

    def test_heavy_runs_start_in_the_order_they_came(self):
        self.start("holder", 2, 3)
        self.until_started("holder")
        heavies = [f"heavy{i}" for i in range(4)]
        for name in heavies:
            self.start(name, 1, 0.5)
            time.sleep(0.5)
        for name in heavies:
            self.until_started(name, within=60)
        order = [n for n in self.started() if n in heavies]
        self.assertEqual(order, heavies)

    def test_a_ticket_left_by_a_dead_guard_holds_nobody_up(self):
        queue = os.path.join(self.root, ".git", "cellix-guard", "queue")
        os.makedirs(queue, exist_ok=True)
        dead = subprocess.Popen(["true"]); dead.wait()
        open(os.path.join(queue, f"1-{dead.pid:07d}"), "w").close()
        self.start("heavy", 1, 0)
        self.until_started("heavy", within=10)
        self.start("light", 2, 0)
        self.until_started("light", within=10)

    def test_a_waiting_job_says_why_in_the_shared_log(self):
        # Every job sat 90 minutes on 19 GB of disk with the reason only in its own output.
        self.start("holder", 2, 30)
        self.until_started("holder")
        self.start("beside", 2, 0, slot_load="0")
        log = os.path.join(self.root, ".git", "cellix-guard", "guard.log")
        deadline = time.monotonic() + 20
        while True:
            lines = open(log).read().splitlines() if os.path.exists(log) else []
            waits = [l for l in lines if "\twaiting: " in l]
            if waits:
                break
            self.assertLess(time.monotonic(), deadline, lines)
            time.sleep(0.1)
        self.assertEqual(len(waits), 1, waits)
        when, label, tree, why = waits[0].split("\t")
        self.assertEqual(label, "beside")
        self.assertTrue(why.startswith("waiting: load "), why)
        self.assertNotIn("beside", self.started())

    def test_a_ticket_whose_pid_now_belongs_to_another_process_holds_nobody_up(self):
        # Codex's batch 1 review, 13: a dead guard's pid reused by a live process kept its
        # ticket at the head of the queue for good.
        queue = os.path.join(self.root, ".git", "cellix-guard", "queue")
        os.makedirs(queue, exist_ok=True)
        other = subprocess.Popen(["sleep", "60"])
        self.addCleanup(other.kill)
        with open(os.path.join(queue, f"0000000001.000000-{other.pid:07d}"), "w") as f:
            f.write("a start time that isn't this process's\n")
        self.start("heavy", 1, 0)
        self.until_started("heavy", within=10)

    def test_an_older_guards_empty_ticket_keeps_its_place_while_its_guard_runs(self):
        # Codex's batch 2 review, 12: worktrees that haven't merged this write empty tickets,
        # and dropping them as stale would leave their heavy runs waiting for good.
        queue = os.path.join(self.root, ".git", "cellix-guard", "queue")
        os.makedirs(queue, exist_ok=True)
        older = subprocess.Popen(["sleep", "60"])
        self.addCleanup(older.kill)
        open(os.path.join(queue, f"1-{older.pid:07d}"), "w").close()
        self.start("heavy", 1, 0)
        time.sleep(5)
        self.assertNotIn("heavy", self.started())
        older.kill()
        older.wait()
        self.until_started("heavy", within=10)

    def test_a_waiting_guard_puts_back_its_own_ticket_if_it_vanishes(self):
        # claude-desk's heavy run waited 45 minutes after an older guard dropped its ticket.
        queue = os.path.join(self.root, ".git", "cellix-guard", "queue")
        self.start("holder", 2, 4)
        self.until_started("holder")
        self.start("heavy", 1, 0)
        deadline = time.monotonic() + 10
        while not [t for t in os.listdir(queue) if not t.startswith(".")]:
            self.assertLess(time.monotonic(), deadline, "the heavy run never queued")
            time.sleep(0.05)
        for t in os.listdir(queue):
            os.remove(os.path.join(queue, t))
        self.until_started("heavy", within=20)

    def test_low_disk_prunes_only_stale_incremental_sessions_of_its_own_worktree(self):
        crate = os.path.join(self.root, "target", "debug", "incremental", "cellix-1")
        stale, fresh = os.path.join(crate, "s-old"), os.path.join(crate, "s-new")
        os.makedirs(os.path.join(self.root, "target", "debug"), exist_ok=True)
        open(os.path.join(self.root, "target", "debug", ".cargo-lock"), "w").close()
        for d in (stale, fresh):
            os.makedirs(d)
            open(os.path.join(d, "dep-graph.bin"), "w").close()
        hours_ago = time.time() - 2 * 3600
        os.utime(stale, (hours_ago, hours_ago))
        self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("job")
        self.assertFalse(os.path.exists(stale))
        self.assertTrue(os.path.exists(fresh))
        log = open(os.path.join(self.root, ".git", "cellix-guard", "guard.log")).read()
        self.assertIn("pruned 1 stale incremental sessions and artifacts", log)

    def test_pruning_removes_whole_sessions_only_under_incremental_roots(self):
        # Codex's batch 3 review, 6: names went through the shell's read, so a newline split one
        # path into two removals, and any '*/incremental/*/s-*' under target matched.
        crate = os.path.join(self.root, "target", "debug", "incremental", "cellix-1")
        split = os.path.join(crate, "s-old\nvictim")
        os.makedirs(os.path.join(self.root, "target", "debug"), exist_ok=True)
        open(os.path.join(self.root, "target", "debug", ".cargo-lock"), "w").close()
        elsewhere = os.path.join(self.root, "target", "tour", "deep", "incremental", "x", "y", "s-old")
        victim = os.path.join(self.root, "victim")
        for d in (split, elsewhere, victim):
            os.makedirs(d)
            open(os.path.join(d, "keep"), "w").close()
        hours_ago = time.time() - 2 * 3600
        for d in (split, elsewhere):
            os.utime(d, (hours_ago, hours_ago))
        self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("job")
        self.assertFalse(os.path.exists(split))
        self.assertTrue(os.path.exists(os.path.join(victim, "keep")))
        self.assertTrue(os.path.exists(elsewhere))
        log = open(os.path.join(self.root, ".git", "cellix-guard", "guard.log")).read()
        self.assertIn("pruned 1 stale incremental sessions and artifacts", log)

    def test_pruning_never_follows_a_link_or_a_folder_outside_cargos_profiles(self):
        # Codex's batch 4 review, 4: a same-depth decoy and a profile linked elsewhere.
        hours_ago = time.time() - 2 * 3600
        decoy = os.path.join(self.root, "target", "tour", "incremental", "x", "s-old")
        lookalike = os.path.join(self.root, "target", "tour", "debug", "incremental", "x", "s-old")
        outside = tempfile.TemporaryDirectory()
        self.addCleanup(outside.cleanup)
        foreign = os.path.join(outside.name, "incremental", "x", "s-old")
        for d in (decoy, lookalike, foreign):
            os.makedirs(d)
            open(os.path.join(d, "keep"), "w").close()
            os.utime(d, (hours_ago, hours_ago))
        os.symlink(outside.name, os.path.join(self.root, "target", "release"))
        self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("job")
        self.assertTrue(os.path.exists(os.path.join(decoy, "keep")))
        self.assertTrue(os.path.exists(os.path.join(lookalike, "keep")))
        self.assertTrue(os.path.exists(os.path.join(foreign, "keep")))

    def test_a_ticket_in_the_systems_zone_keeps_its_place_whatever_the_readers_zone(self):
        # Guards before 2026-12-18 08:00 wrote start times in the system's zone. Read in UTC
        # alone, their live tickets were dropped and a heavy run lost its turn for 90 minutes.
        queue = os.path.join(self.root, ".git", "cellix-guard", "queue")
        os.makedirs(queue, exist_ok=True)
        older = subprocess.Popen(["sleep", "60"])
        self.addCleanup(older.kill)
        system_zone = {k: v for k, v in os.environ.items() if k != "TZ"}
        started = subprocess.run(["ps", "-o", "lstart=", "-p", str(older.pid)],
                                 env={**system_zone, "LC_ALL": "C"},
                                 capture_output=True, text=True, check=True).stdout
        with open(os.path.join(queue, f"0000000001.000000-{older.pid:07d}"), "w") as f:
            f.write(started)
        self.start("heavy", 1, 0, TZ="UTC")
        time.sleep(5)
        self.assertNotIn("heavy", self.started())
        older.kill()
        older.wait()
        self.until_started("heavy", within=10)

    def test_low_disk_prunes_by_how_close_it_is_to_the_floor(self):
        # Under 30 GB a session left alone for an hour goes; under 22 GB, one left for ten
        # minutes. One touched a minute ago always stays.
        crate = os.path.join(self.root, "target", "debug", "incremental", "cellix-1")
        os.makedirs(os.path.join(self.root, "target", "debug"), exist_ok=True)
        open(os.path.join(self.root, "target", "debug", ".cargo-lock"), "w").close()
        ages = {"s-twenty": 20 * 60, "s-ninety": 90 * 60, "s-now": 60}
        def make():
            for name, age in ages.items():
                d = os.path.join(crate, name)
                os.makedirs(d, exist_ok=True)
                t = time.time() - age
                os.utime(d, (t, t))
        make()
        first = self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000", CELLIX_GUARD_PRUNE_ALL_GB="0")
        self.until_started("job")
        first.wait()
        self.assertEqual(sorted(os.listdir(crate)), ["s-now", "s-twenty"])
        make()
        self.start("job2", 2, 0, CELLIX_GUARD_PRUNE_GB="100000", CELLIX_GUARD_PRUNE_ALL_GB="100000")
        self.until_started("job2")
        self.assertEqual(os.listdir(crate), ["s-now"])

    def test_low_disk_also_prunes_a_profiles_artifacts_untouched_for_a_day(self):
        debug = os.path.join(self.root, "target", "debug")
        os.makedirs(os.path.join(debug, "incremental"), exist_ok=True)
        open(os.path.join(debug, ".cargo-lock"), "w").close()
        old, new = os.path.join(debug, "deps", "libold-1.rlib"), os.path.join(debug, "deps", "libnew-2.rlib")
        os.makedirs(os.path.dirname(old))
        for f in (old, new):
            open(f, "w").close()
        two_days = time.time() - 2 * 86400
        os.utime(old, (two_days, two_days))
        self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("job")
        self.assertFalse(os.path.exists(old))
        self.assertTrue(os.path.exists(new))

    def test_low_disk_prunes_a_crates_older_build_in_deps_beside_a_newer_one(self):
        # The Mac's targets keep every build of a crate in deps/, named <crate>-<hash>: on
        # 2026-12-21 a worktree held 38 test binaries a newer build had replaced (2 GB), all
        # under a day old, so only a hand prune found them (claude-2).
        debug = os.path.join(self.root, "target", "debug")
        deps = os.path.join(debug, "deps")
        os.makedirs(os.path.join(debug, "incremental"), exist_ok=True)
        os.makedirs(deps)
        open(os.path.join(debug, ".cargo-lock"), "w").close()
        old, new, lone = time.time() - 13 * 3600, time.time() - 600, time.time() - 13 * 3600

        def make(names, when):
            paths = [os.path.join(deps, n) for n in names]
            for p in paths:
                if p.endswith(".dSYM"):
                    os.makedirs(os.path.join(p, "Contents"))
                    open(os.path.join(p, "Contents", "Info.plist"), "w").close()
                else:
                    open(p, "w").close()
                os.utime(p, (when, when))
            return paths

        # A test binary with what rustc leaves beside it, and the build that replaced it.
        a, b = "a" * 16, "b" * 16
        replaced = make([f"cellix-{a}", f"cellix-{a}.d", f"cellix-{a}.dSYM",
                         f"cellix-{a}.x1y2z3.0abc.rcgu.o"], old)
        kept = make([f"cellix-{b}", f"cellix-{b}.d"], new)
        # A library, whose .rlib and .rmeta carry lib before the name and whose .d doesn't:
        # libc's are liblibc-<hash>.rlib and libc-<hash>.d.
        c, d = "c" * 16, "d" * 16
        replaced += make([f"liblibc-{c}.rlib", f"liblibc-{c}.rmeta", f"libc-{c}.d"], old)
        kept += make([f"liblibc-{d}.rlib", f"liblibc-{d}.rmeta", f"libc-{d}.d"], new)
        # A crate built once, long ago, is still the one cargo uses: nothing newer replaced it.
        kept += make([f"libsyn-{'e' * 16}.rlib", f"syn-{'e' * 16}.d"], lone)
        # A build of the same crate with other features, written long ago but read by a build
        # since, is still in use: rustc reads a dependency's .rmeta, a test run its binary.
        g = "1" * 16
        for p in make([f"liblibc-{g}.rlib", f"liblibc-{g}.rmeta", f"libc-{g}.d"], old):
            os.utime(p, (new, old))
            kept.append(p)
        # Another crate's name that merely starts the same isn't a newer build of it.
        kept += make([f"libcellix_wire-{'f' * 16}.rlib", f"cellix_wire-{'f' * 16}.d"], old)
        # A link is never followed or removed.
        outside = tempfile.TemporaryDirectory()
        self.addCleanup(outside.cleanup)
        link = os.path.join(deps, f"cellix-{'9' * 16}")
        os.symlink(outside.name, link)
        os.utime(link, (old, old), follow_symlinks=False)
        self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("job")
        self.jobs[-1].wait()
        for p in replaced:
            self.assertFalse(os.path.lexists(p), f"{os.path.basename(p)} stayed")
        for p in kept + [link]:
            self.assertTrue(os.path.lexists(p), f"{os.path.basename(p)} went")
        log = open(os.path.join(self.root, ".git", "cellix-guard", "guard.log")).read()
        self.assertIn(f"pruned {len(replaced)} stale incremental sessions and artifacts", log)

    def test_low_disk_prunes_a_crates_older_units_in_build_beside_a_newer_one(self):
        # Cargo keeps each unit in build/<crate>/<hash>. The guard looked at build/<crate>, which
        # every build touches, so 98 GB of replaced units stayed (2026-12-31).
        debug = os.path.join(self.root, "target", "debug")
        os.makedirs(os.path.join(debug, "incremental"), exist_ok=True)
        open(os.path.join(debug, ".cargo-lock"), "w").close()
        old, new = time.time() - 13 * 3600, time.time() - 600

        def unit(crate, name, written, read=None):
            path = os.path.join(debug, "build", crate, name)
            os.makedirs(os.path.join(path, "out"))
            made = os.path.join(path, "out", "lib.rmeta")
            open(made, "w").close()
            os.utime(made, (read or written, written))
            for folder in (os.path.dirname(made), path):
                os.utime(folder, (written, written))
            return path

        replaced = unit("cellix", "a" * 16, old)
        kept = [unit("cellix", "b" * 16, new),
                # Written long ago and read by a build since.
                unit("cellix", "c" * 16, old, read=new),
                # No hash, so it isn't a unit.
                unit("cellix", "not-a-hash-name!", old),
                # The only build of its crate is the one cargo uses, however old.
                unit("syn", "d" * 16, old)]
        outside = tempfile.TemporaryDirectory()
        self.addCleanup(outside.cleanup)
        os.makedirs(os.path.join(outside.name, "e" * 16))
        os.symlink(outside.name, os.path.join(debug, "build", "linked"))
        kept.append(os.path.join(outside.name, "e" * 16))
        self.start("job", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("job")
        self.assertFalse(os.path.exists(replaced))
        for p in kept:
            self.assertTrue(os.path.exists(p), f"{p} went")

    def test_every_job_keeps_only_the_newest_build_of_each_example(self):
        # Every tour built the console example again, and one worktree kept 865 builds of it,
        # 3.8 GB, on 2026-12-23 (#140): examples go at every job, not only on a low disk.
        debug = os.path.join(self.root, "target", "debug")
        examples = os.path.join(debug, "examples")
        os.makedirs(examples)
        open(os.path.join(debug, ".cargo-lock"), "w").close()
        older, old, recent = time.time() - 5 * 86400, time.time() - 3 * 3600, time.time() - 600

        def make(names, when):
            paths = [os.path.join(examples, n) for n in names]
            for p in paths:
                open(p, "w").close()
                os.utime(p, (when, when))
            return paths

        a, b, c, d = "a" * 16, "b" * 16, "c" * 16, "d" * 16
        gone = make([f"console-{a}", f"console-{a}.d", f"libconsole-{a}.rmeta"], older)
        gone += make([f"console-{b}", f"console-{b}.d"], old)
        gone += make([f"spin-{c}", f"spin-{c}.d"], older)
        # One used lately stays, as does the newest of a name however long ago it was used, the
        # only one of a name, and what isn't a build (the link cargo makes to the newest).
        kept = make([f"console-{'e' * 16}", f"console-{'e' * 16}.d"], recent)
        kept += make([f"spin-{'f' * 16}", f"spin-{'f' * 16}.d", "console"], old)
        kept += make([f"wheel-{d}", f"wheel-{d}.d"], older)
        self.start("job", 2, 0)
        self.until_started("job")
        self.jobs[-1].wait()
        for p in gone:
            self.assertFalse(os.path.lexists(p), f"{os.path.basename(p)} stayed")
        for p in kept:
            self.assertTrue(os.path.lexists(p), f"{os.path.basename(p)} went")
        log = open(os.path.join(self.root, ".git", "cellix-guard", "guard.log")).read()
        self.assertIn(f"pruned {len(gone)} older example builds", log)

    def test_under_the_mark_another_worktrees_idle_target_goes_whole(self):
        # One target per worktree cost 120 GB in an evening on 2026-12-23 (#140); which ones may
        # go is harness/test_prune_targets.py's. The guard prunes them only under its mark.
        beside = tempfile.TemporaryDirectory()
        self.addCleanup(beside.cleanup)
        other = os.path.join(beside.name, "other")
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", self.root,
                        "commit", "-q", "--allow-empty", "-m", "a"], check=True)
        subprocess.run(["git", "-C", self.root, "worktree", "add", "-q", "--detach", other],
                       check=True)
        target = os.path.realpath(os.path.join(other, "target"))
        os.makedirs(os.path.join(target, "debug"))
        with open(os.path.join(target, "CACHEDIR.TAG"), "w") as f:
            f.write("Signature: 8a477f597d28d172789f06886806bc55\n")
        when = time.time() - 9 * 3600
        for p in (os.path.join(target, "debug"), os.path.join(target, "CACHEDIR.TAG"), target):
            os.utime(p, (when, when))
        self.start("above", 2, 0)
        self.until_started("above")
        self.jobs[-1].wait()
        self.assertTrue(os.path.isdir(target), "it went with the disk over the mark")
        self.start("under", 2, 0, CELLIX_GUARD_TARGETS_GB="100000")
        self.until_started("under")
        self.jobs[-1].wait()
        self.assertFalse(os.path.lexists(target))
        log = open(os.path.join(self.root, ".git", "cellix-guard", "guard.log")).read()
        self.assertIn(f"\tunder\t", log)
        self.assertRegex(log, rf"\tremoved {target}: 0 MB, left alone 9 h")

    def test_low_disk_never_prunes_a_worktree_another_job_is_building_in(self):
        # Codex's batch 7 review, 1: a second slot's guard pruned the first job's build.
        crate = os.path.join(self.root, "target", "debug", "incremental", "cellix-1")
        os.makedirs(os.path.join(self.root, "target", "debug"), exist_ok=True)
        open(os.path.join(self.root, "target", "debug", ".cargo-lock"), "w").close()
        stale = os.path.join(crate, "s-old")
        os.makedirs(stale)
        hours_ago = time.time() - 2 * 3600
        os.utime(stale, (hours_ago, hours_ago))
        self.start("building", 2, 6)
        self.until_started("building")
        self.start("beside", 2, 0, CELLIX_GUARD_PRUNE_GB="100000")
        self.until_started("beside")
        self.assertTrue(os.path.exists(stale), "pruned while another job ran in this worktree")

    def test_a_two_slot_job_keeps_its_turn_behind_later_two_slot_jobs(self):
        # 2026-12-19: a verify run with CELLIX_GUARD_SLOTS=2 took no ticket, and waited 90
        # minutes while later jobs took both slots as they freed.
        self.start("hold1", 2, 3)
        self.until_started("hold1")
        self.start("hold2", 2, 3)
        self.until_started("hold2")
        self.start("first", 2, 1)
        later = [f"later{i}" for i in range(4)]
        for name in later:
            time.sleep(0.5)
            self.start(name, 2, 1)
        for name in ["first"] + later:
            self.until_started(name, within=60)
        order = self.started()
        for name in later:
            self.assertLess(order.index("first"), order.index(name), order)

    def test_a_one_slot_job_waiting_holds_back_only_the_first_slot(self):
        # A heavy run waiting for the first slot leaves the second to a later two-slot job.
        self.start("hold", 2, 4)
        self.until_started("hold")
        self.start("heavy", 1, 1)
        time.sleep(0.5)
        self.start("light", 2, 1)
        self.until_started("light", within=10)
        self.assertNotIn("heavy", self.started())

    def test_a_job_held_beside_another_keeps_its_turn_for_the_first_slot(self):
        # claude-review, 2026-12-19: a two-slot job in the second slot, held by the load
        # rule, dropped its ticket on taking the slot, so every later job took the first slot
        # before it as it freed.
        self.start("holder", 2, 3)
        self.until_started("holder")
        self.start("waiter", 2, 1, slot_load="0")
        time.sleep(1)
        self.start("late", 2, 1)
        self.until_started("waiter", within=30)
        self.until_started("late", within=30)
        order = self.started()
        self.assertLess(order.index("waiter"), order.index("late"), order)


if __name__ == "__main__":
    unittest.main()
