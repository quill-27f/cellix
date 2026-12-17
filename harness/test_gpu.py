import os
import subprocess
import sys
import time
from unittest import mock
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gpu import assess, measure, unsampled_live, MIB


def mappings(surface, accelerator):
    return {"IOSurface": {"dirty": surface * MIB, "clean": 0},
            "IOAccelerator (graphics)": {"dirty": accelerator * MIB, "clean": 0},
            "Malloc": {"dirty": 5000 * MIB, "clean": 0}}


class GPU(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "darwin", "macOS libproc")
    def test_ps_timeout_still_charges_the_live_job(self):
        def timeout(args, **kw):
            raise subprocess.TimeoutExpired(args, kw["timeout"])

        me = os.getpid()
        with mock.patch("subprocess.run", side_effect=timeout):
            report = measure({me})
            self.assertGreater(report["physical_plus_graphics"][me], 0)
            self.assertTrue(assess(report, {me}, 0)[0])
            with mock.patch("gpu.process_charge", side_effect=RuntimeError("unmeasured")):
                with self.assertRaisesRegex(RuntimeError, "unmeasured"):
                    measure({me})

    def test_footprint_timeout_charges_every_live_member_or_fails(self):
        def timeout(args, **kw):
            self.assertLessEqual(kw["timeout"], 0.5)
            raise subprocess.TimeoutExpired(args, kw["timeout"])

        with mock.patch("subprocess.run", side_effect=timeout), \
                mock.patch("gpu.unsampled_live", return_value={11, 12}), \
                mock.patch("gpu.alive", return_value=True), \
                mock.patch("gpu.process_charge", side_effect=[20 * MIB, 13 * MIB]) as read:
            report = measure({11, 12})
            self.assertEqual({call.args[0] for call in read.call_args_list}, {11, 12})
            self.assertFalse(assess(report, {11, 12}, 33)[0])
            over, evidence = assess(report, {11, 12}, 32)
            self.assertTrue(over)
            for pid in (11, 12):
                self.assertIn(f"{pid}(physical+graphics)", evidence)
            read.side_effect = RuntimeError("no measurements")
            with self.assertRaisesRegex(RuntimeError, "no measurements"):
                measure({11, 12})

    @unittest.skipUnless(sys.platform == "darwin", "macOS libproc")
    def test_timeout_charges_a_real_childs_physical_memory(self):
        from gpu import process_charge
        with subprocess.Popen([sys.executable, "-c",
                               "import time; x = bytes([1]) * (8*1024*1024); print('ok', flush=True); time.sleep(5)"],
                              stdout=subprocess.PIPE) as child:
            try:
                self.assertEqual(child.stdout.readline(), b"ok\n")
                self.assertGreaterEqual(process_charge(child.pid), 8 * MIB)
            finally:
                child.terminate()

    def test_unreaped_helper_does_not_hide_the_live_job(self):
        with subprocess.Popen(["true"]) as child:
            deadline = time.monotonic() + 3
            while b"Z" not in subprocess.check_output(
                    ["/bin/ps", "-o", "state=", "-p", str(child.pid)]):
                self.assertLess(time.monotonic(), deadline)
            # footprint cannot sample a zombie, even though kill(pid, 0) works.
            if sys.platform == "darwin":
                with mock.patch("subprocess.run", side_effect=subprocess.TimeoutExpired("ps", 3)):
                    self.assertEqual(unsampled_live({os.getpid(), child.pid}), {os.getpid()})
            run = subprocess.run

            def sample(args, **kw):
                if args[0] != "/usr/bin/footprint":
                    return run(args, **kw)
                if str(child.pid) not in args[3:]:
                    with open(args[2], "w") as out:
                        out.write('{"processes":[{"pid":%d}]}' % os.getpid())
                return subprocess.CompletedProcess(args, 1, stderr=b"missing helper")

            with mock.patch("subprocess.run", side_effect=sample):
                report = measure({os.getpid(), child.pid})
                self.assertEqual(report["processes"], [{"pid": os.getpid()}])
                self.assertIsNone(measure({child.pid}))

    def test_macos_teardown_before_reaping(self):
        sample = "46628 ?NEs\n46751 ?NE\n46893 Z\n46626 SN\n46624 ?N\n"
        with mock.patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, sample)), \
                mock.patch("gpu.alive", return_value=True):
            self.assertEqual(unsampled_live({46628, 46751, 46893, 46626, 46624}), {46626, 46624})

    def test_unmeasured_live_process_is_still_an_error(self):
        run = subprocess.run

        def fail(args, **kw):
            if args[0] == "/usr/bin/footprint":
                return subprocess.CompletedProcess(args, 1, stderr=b"missing job")
            return run(args, **kw)

        with mock.patch("subprocess.run", side_effect=fail):
            with self.assertRaisesRegex(RuntimeError, "missing job"):
                measure({os.getpid()})

    def test_ghostty_privileged_login_is_charged_without_losing_its_children(self):
        # The macOS login process is root. footprint rejects the entire
        # request if asked to inspect it. The shell still belongs to the job.
        sample = "11 S 501 900 /Applications/Ghostty.app/Contents/MacOS/ghostty\n" \
                 "12 Ss+ 0 2048 /usr/bin/login\n13 S 501 800 /bin/sh\n14 S 501 1024 /usr/bin/login\n"
        def inspect(args, **kw):
            if args[0] == "/bin/ps":
                return subprocess.CompletedProcess(args, 0, stdout=sample)
            if "12" not in args[3:]:
                self.assertEqual(set(args[3:]), {"11", "13", "14"})
                with open(args[2], "w") as out:
                    import json
                    json.dump({"bytes per unit": 1, "summary": mappings(30, 0),
                               "processes": [{"pid": p, "name": "client",
                                              "categories": mappings(10, 0)}
                                             for p in (11, 13, 14)]}, out)
            return subprocess.CompletedProcess(args, 1, stderr=b"unable to find pid 12")
        with mock.patch("subprocess.run", side_effect=inspect), mock.patch("gpu.alive", return_value=True):
            pids = {11, 12, 13, 14}
            report = measure(pids)
            self.assertFalse(assess(report, pids, 32)[0])
            over, evidence = assess(report, pids, 31)
            self.assertTrue(over)
            self.assertIn("12(login RSS)=2097152B", evidence)

    def test_only_the_guarded_tree_can_exceed_the_budget(self):
        report = {"bytes per unit": 1, "processes": [
            {"pid": 20, "name": "launcher", "categories": mappings(0, 0)},
            {"pid": 21, "name": "scene", "categories": mappings(42, 1)},
            {"pid": 99, "name": "outside", "categories": mappings(0, 1500)}],
            "summary": mappings(42, 1501)}
        over, log = assess(report, {20, 21}, 1024)
        self.assertFalse(over)
        self.assertNotIn("outside", log)
        self.assertIn(f"21(scene)={43 * MIB}B", log)
        over, log = assess(report, {20, 21, 99}, 1024)
        self.assertTrue(over)
        self.assertIn(f"99(outside)={1500 * MIB}B", log)

    def test_shared_surfaces_count_once_and_the_limit_is_exact(self):
        report = {"bytes per unit": 1, "processes": [
            {"pid": pid, "name": "window", "categories": mappings(768, 128)}
            for pid in (1, 2)], "summary": mappings(768, 256)}
        self.assertFalse(assess(report, {1, 2}, 1024)[0])
        report["summary"]["IOSurface"]["wired"] = 768 * MIB
        self.assertFalse(assess(report, {1, 2}, 1024)[0])
        report["summary"]["IOSurface"]["wired"] += 1
        self.assertTrue(assess(report, {1, 2}, 1024)[0])


if __name__ == "__main__":
    unittest.main()
