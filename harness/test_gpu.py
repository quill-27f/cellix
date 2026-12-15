import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gpu import assess, MIB


def mappings(surface, accelerator):
    return {"IOSurface": {"dirty": surface * MIB, "clean": 0},
            "IOAccelerator (graphics)": {"dirty": accelerator * MIB, "clean": 0},
            "Malloc": {"dirty": 5000 * MIB, "clean": 0}}


class GPU(unittest.TestCase):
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
