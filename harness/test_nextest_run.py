"""harness/nextest-run.py runs cargo-nextest and prints what verify's proof reads (to-do #140).

`harness/x verify` proves a feature by the line `test <path::name> ... ok` in the check's log,
which is what libtest prints. nextest prints `PASS [ 0.1s] (3/9) <binary> <path::name>`; the
runner passes everything through and adds libtest's line for each test, with nextest's own exit
code, so the proof reads the same whichever ran the tests.
"""
import os
import stat
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
RUNNER = os.path.join(HERE, "nextest-run.py")


class NextestRun(unittest.TestCase):
    def run_with(self, output, code=0, args=("--workspace",), listing=""):
        """Runs the runner with a fake `cargo` that prints `output` and exits with `code`."""
        with tempfile.TemporaryDirectory() as d:
            cargo = os.path.join(d, "cargo")
            with open(cargo, "w") as f:
                f.write("#!/bin/sh\n[ \"$2\" = list ] && { cat <<'EOF'\n%s\nEOF\nexit 0; }\n"
                        "cat <<'EOF'\n%s\nEOF\necho \"args: $* threads=$NEXTEST_TEST_THREADS\"\nexit %d\n"
                        % (listing, output, code))
            os.chmod(cargo, os.stat(cargo).st_mode | stat.S_IXUSR)
            env = dict(os.environ, PATH=d + os.pathsep + os.environ["PATH"], RUST_TEST_THREADS="3")
            env.pop("NEXTEST_TEST_THREADS", None)
            return subprocess.run([sys.executable, "-I", RUNNER, *args], env=env,
                                  capture_output=True, text=True, timeout=60)

    def test_a_pass_reads_as_libtests_ok_line(self):
        done = self.run_with(
            "        PASS [   0.010s] (  1/3) cellix-wire browser::tests::a_test\n"
            "        PASS [   0.011s] (  2/3) cellix-wire::golden the_encoding_is_unchanged")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("\ntest browser::tests::a_test ... ok\n", "\n" + done.stdout)
        self.assertIn("\ntest the_encoding_is_unchanged ... ok\n", "\n" + done.stdout)
        # What nextest printed stays.
        self.assertIn("PASS [   0.010s]", done.stdout)

    def test_a_failure_and_a_skip_read_as_failed_and_ignored_and_the_exit_stays(self):
        done = self.run_with(
            "        FAIL [   0.010s] (  1/3) cellix a::b::broken\n"
            "        SKIP [         ] (  2/3) cellix a::b::heavy\n"
            "     Summary [   0.5s] 3 tests run: 1 failed", code=100)
        self.assertEqual(done.returncode, 100)
        self.assertIn("\ntest a::b::broken ... FAILED\n", "\n" + done.stdout)
        self.assertIn("\ntest a::b::heavy ... ignored\n", "\n" + done.stdout)

    def test_a_test_marked_ignored_reads_as_ignored_though_nextest_never_names_it(self):
        # verify says which features its run could not prove by the tests libtest named ignored.
        listing = ('{"rust-suites": {"cellix": {"testcases": {'
                   '"a::runs": {"ignored": false}, "a::needs_a_tool": {"ignored": true}}}}}')
        done = self.run_with("        PASS [   0.010s] (  1/1) cellix a::runs", listing=listing,
                             args=("-p", "cellix", "--partition", "hash:1/2"))
        self.assertIn("\ntest a::needs_a_tool ... ignored\n", "\n" + done.stdout)
        self.assertNotIn("test a::runs ... ignored", done.stdout)

    def test_it_runs_nextest_with_the_guards_threads_and_without_stopping_at_the_first_failure(self):
        done = self.run_with("", args=("--workspace", "--exclude", "cellix"))
        self.assertIn("args: nextest run --no-fail-fast --status-level skip --final-status-level fail "
                      "--workspace --exclude cellix threads=3", done.stdout)


if __name__ == "__main__":
    unittest.main()
