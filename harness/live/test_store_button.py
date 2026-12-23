"""The store-button run's clean-up, proved with stand-in programs and no window: a child that
hangs, one that fails, one that passes and one that is told to stop, each with a helper of its own
that must be gone afterwards, and a log and a result left behind each time.

    python3 -I harness/live/test_store_button.py
"""
import os, signal, subprocess, sys, tempfile, time, unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "browser_store_button.py")
ROOT = os.path.dirname(os.path.dirname(HERE))


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return subprocess.run(["ps", "-o", "state=", "-p", str(pid)], capture_output=True,
                          text=True).stdout.strip() not in ("", "Z")


class Run(unittest.TestCase):
    def go(self, body, cap="3", stop_after=None):
        home = tempfile.mkdtemp(prefix="sb.")
        work = os.path.join(home, "work")
        os.makedirs(work)
        helper = os.path.join(home, "helper.pid")
        fake = os.path.join(home, "fake.sh")
        with open(fake, "w") as f:
            # A helper of its own, as Chromium's renderer is, that outlives its parent.
            f.write(f"#!/bin/sh\nsleep 300 &\necho $! > '{helper}'\n{body}\n")
        os.chmod(fake, 0o755)
        env = {**os.environ, "HOME": home, "STORE_BUTTON_BIN": fake, "STORE_BUTTON_CAP": cap}
        p = subprocess.Popen([sys.executable, "-I", SCRIPT, "--local"], cwd=work if False else ROOT,
                             env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if stop_after:
            # Only once the child has started and left its helper's number: under load the
            # script itself can take longer than any fixed wait to get that far.
            end = time.time() + 25
            while not os.path.exists(helper) and time.time() < end:
                time.sleep(0.1)
            time.sleep(stop_after)
            p.send_signal(signal.SIGTERM)
        out = p.communicate(timeout=30)[0]
        with open(helper) as f:
            pid = int(f.read())
        time.sleep(0.3)
        return p.returncode, out, pid

    def result(self):
        with open(os.path.join(ROOT, "target/hand/store-button.result")) as f:
            return f.read().strip()

    def test_a_child_that_hangs_is_ended_with_its_helper(self):
        code, out, helper = self.go("sleep 300", cap="2")
        self.assertEqual(code, 124, out)
        self.assertFalse(alive(helper), "the helper outlived a hung run")
        self.assertIn("timed out after 2 s", out)
        self.assertEqual(self.result(), "fail exit=124")

    def test_a_child_that_fails_leaves_its_log_and_no_helper(self):
        code, out, helper = self.go("echo 'store-button: the button never pressed'; exit 3")
        self.assertEqual(code, 3, out)
        self.assertIn("the button never pressed", out)
        self.assertFalse(alive(helper), "the helper outlived a failed run")
        self.assertEqual(self.result(), "fail exit=3")

    def test_a_child_that_passes_is_cleaned_up_too(self):
        code, out, helper = self.go("echo 'store-button: id heard'; exit 0")
        self.assertEqual(code, 0, out)
        self.assertFalse(alive(helper))
        self.assertEqual(self.result(), "pass exit=0")

    def test_a_stop_signal_ends_the_run_and_its_helper(self):
        code, out, helper = self.go("sleep 300", cap="60", stop_after=2)
        self.assertNotEqual(code, 0, out)
        self.assertFalse(alive(helper), "the helper outlived a stopped run")

    def test_the_persons_own_home_and_the_real_store_are_refused(self):
        import pwd
        own = {**os.environ, "HOME": pwd.getpwuid(os.getuid()).pw_dir}
        r = subprocess.run([sys.executable, "-I", SCRIPT, "--local"], env=own, cwd=ROOT,
                           capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("scene_home", r.stdout + r.stderr)
        r = subprocess.run([sys.executable, "-I", SCRIPT], env=own, cwd=ROOT,
                           capture_output=True, text=True)
        self.assertIn("not covered", r.stdout + r.stderr)


if __name__ == "__main__":
    unittest.main()
