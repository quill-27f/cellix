"""harness/ci_parity.py: CI proves features by verify's own commands."""
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import ci_parity  # noqa: E402


def read(path):
    with open(os.path.join(ROOT, path)) as f:
        return f.read()


def at(commit, path):
    return subprocess.run(["git", "show", f"{commit}:{path}"], cwd=ROOT, check=True,
                          capture_output=True, text=True).stdout


class Parity(unittest.TestCase):
    def test_this_trees_ci_and_verify_match(self):
        self.assertEqual(ci_parity.problems(read(".github/workflows/ci.yml"), read("harness/x")),
                         [])

    @unittest.skipUnless(subprocess.run(["git", "cat-file", "-e", "e8d83e96^{commit}"], cwd=ROOT,
                                        capture_output=True).returncode == 0,
                         "0.39.0's commit isn't in this clone")
    def test_0390s_ci_is_caught(self):
        # What 0.39.0 shipped with: Desktop's tests without cli-smoke in CI, with it in verify.
        found = ci_parity.problems(at("e8d83e96", ".github/workflows/ci.yml"),
                                   at("e8d83e96", "harness/x"))
        said = "\n".join(found)
        self.assertIn("harness/x desktop doesn't run harness/desktop-test.sh", said)
        self.assertIn("CI's desktop job doesn't run `bash harness/desktop-test.sh`", said)
        self.assertIn("runs Desktop's tests by a command of its own", said)
        self.assertIn("stops at the first feature missing", said)

    def test_a_desktop_run_on_linux_only_is_caught(self):
        ci = read(".github/workflows/ci.yml").replace(
            "Desktop's fmt, Clippy and tests, as harness/x desktop runs them\n"
            "        if: runner.os != 'Windows'",
            "Desktop's fmt, Clippy and tests, as harness/x desktop runs them\n"
            "        if: runner.os == 'Linux'")
        self.assertIn("CI runs `bash harness/desktop-test.sh` on some systems only, not every "
                      "one but Windows", ci_parity.problems(ci, read("harness/x")))

    def test_a_second_desktop_test_command_is_caught(self):
        ci = read(".github/workflows/ci.yml").replace(
            "      - name: Every Desktop feature marked passing passed",
            "      - run: cargo test --manifest-path desktop/Cargo.toml --locked\n"
            "      - name: Every Desktop feature marked passing passed", 1)
        self.assertTrue(any("command of its own" in p
                            for p in ci_parity.problems(ci, read("harness/x"))))

    def test_a_check_job_that_filters_its_tests_is_caught(self):
        ci = read(".github/workflows/ci.yml").replace(
            "- run: cargo test --workspace --no-fail-fast 2>&1 | tee test.log",
            "- run: cargo test --workspace --no-fail-fast --lib 2>&1 | tee test.log")
        self.assertTrue(any("whole into test.log" in p
                            for p in ci_parity.problems(ci, read("harness/x"))))

    def test_the_linux_check_here_runs_desktops_script_after_building_the_cli(self):
        inner = read("harness/linux/check-inner.sh")
        self.assertEqual(ci_parity.linux_problems(inner), [])
        build = f"check cli {ci_parity.BUILD}\n"
        self.assertIn(build, inner)
        self.assertTrue(any("first" in p
                            for p in ci_parity.linux_problems(inner.replace(build, ""))))

    @unittest.skipUnless(subprocess.run(["git", "cat-file", "-e", "d5e09742b^{commit}"], cwd=ROOT,
                                        capture_output=True).returncode == 0,
                         "0.41.3's commit isn't in this clone")
    def test_0413s_linux_check_is_caught(self):
        said = "\n".join(ci_parity.linux_problems(
            at("d5e09742b", "harness/linux/check-inner.sh")))
        self.assertIn("doesn't run `bash harness/desktop-test.sh`", said)
        self.assertIn("by a command of its own", said)


if __name__ == "__main__":
    unittest.main()
