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
    def test_unreaped_helper_does_not_hide_the_live_job(self):
        with subprocess.Popen(["true"]) as child:
            deadline = time.monotonic() + 3
            while b"Z" not in subprocess.check_output(
                    ["/bin/ps", "-o", "state=", "-p", str(child.pid)]):
                self.assertLess(time.monotonic(), deadline)
            # footprint cannot sample a zombie, even though kill(pid, 0) works.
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
