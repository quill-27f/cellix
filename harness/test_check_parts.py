"""Check's guarded parts run in the order agreed for #140, and none is left out.

On 2026-12-23 Desktop's tests failed after an hour of cellix's: the parts quickest or most often
failing now come first, Desktop's among them when verify asks, so its failure comes early. What
each part runs, and the log verify's proof reads, are the same as before.

    python3 -IB harness/test_check_parts.py
"""
import os
import re
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
X = os.path.join(HERE, "x")

# Each part by words its command has, in the order they run.
ORDER = [
    ("lint", "cargo clippy --workspace --all-targets"),
    ("doc tests", "-p cellix --doc"),
    ("air", "--manifest-path harness/air/Cargo.toml --target-dir target/air"),
    ("the workspace but cellix", "--workspace --exclude cellix"),
    ("the CLI Desktop's guest tests run", "cargo build -q -p cellix"),
    ("Desktop's fmt, Clippy and tests", "bash harness/desktop-test.sh"),
    ("cellix's integration tests", "-p cellix --test *"),
    ("cellix's own tests", "-p cellix --lib --bins"),
]


def planned(desktop):
    env = {k: v for k, v in os.environ.items() if not k.startswith("CELLIX_")}
    env["CELLIX_CHECK_DRY"] = "1"
    if desktop:
        env["CELLIX_CHECK_DESKTOP"] = "1"
    out = subprocess.run(["bash", X, "check"], cwd=ROOT, env=env, capture_output=True,
                         text=True, timeout=60)
    assert out.returncode == 0, out.stdout + out.stderr
    return [line[len("would run: "):] for line in out.stdout.splitlines()
            if line.startswith("would run: ")]


class CheckParts(unittest.TestCase):
    def which(self, runs):
        found = []
        for run in runs:
            # Lint names air's folder too, for its Clippy: a part is lint's or another's.
            names = [name for name, words in ORDER if words in run
                     and (name == "lint") == ("cargo clippy" in run)]
            self.assertEqual(len(names), 1, f"{run!r} is {names or 'no part agreed'}")
            found.append(names[0])
        return found

    def test_verifys_check_runs_every_part_once_quickest_and_desktop_first(self):
        self.assertEqual(self.which(planned(desktop=True)), [name for name, _ in ORDER])

    def test_check_alone_runs_the_same_parts_but_desktops(self):
        self.assertEqual(self.which(planned(desktop=False)),
                         [name for name, words in ORDER if "desktop" not in words.lower()
                          and words != "cargo build -q -p cellix"])

    def test_verify_has_desktop_run_inside_checks_order_and_log(self):
        with open(X) as f:
            task = re.search(r"^  verify\)(.*?);;", f.read(), re.M | re.S).group(1)
        self.assertIn('CELLIX_CHECK_DESKTOP=1 "$0" check 2>&1 | tee "$log"', task)
        self.assertNotIn('"$0" desktop', task, "Desktop would run twice, or outside check's slot")


if __name__ == "__main__":
    unittest.main()
