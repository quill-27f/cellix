"""Runs cargo-nextest the way `cargo test` is run here, for the check (to-do #140).

  python3 -I harness/nextest-run.py <cargo-nextest selection arguments>

It runs `cargo nextest run` on all the tests, whatever fails, as many at once as the guard
allows (RUST_TEST_THREADS), and prints everything nextest prints. After each test's line it
adds libtest's: `test <path::name> ... ok` (FAILED, or ignored for a skip), which is what
`harness/x verify` reads to prove a feature's test ran, so the proof is the same whichever tool
ran the tests. Its exit is nextest's.
"""
import json
import os
import re
import subprocess
import sys

# `PASS [   0.010s] (  1/39) cellix-wire browser::tests::a_test`: the binary's id, then the
# test's name, which libtest prints with its module path and without the binary.
LINE = re.compile(r"^\s*(PASS|FAIL|SKIP|TIMEOUT|LEAK|SIGSEGV|SIGABRT|SIGKILL|SIGTERM)\b[^\]]*\]\s*"
                  r"(?:\(\s*\d+/\s*\d+\)\s*)?(\S+)\s+(\S+)\s*$")
VERDICT = {"PASS": "ok", "LEAK": "ok", "SKIP": "ignored"}


def main(argv):
    env = dict(os.environ)
    if "RUST_TEST_THREADS" in env:
        env.setdefault("NEXTEST_TEST_THREADS", env["RUST_TEST_THREADS"])
    cmd = ["cargo", "nextest", "run", "--no-fail-fast", "--status-level", "skip",
           "--final-status-level", "fail", *argv]
    child = subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                             text=True, errors="replace")
    for line in child.stdout:
        sys.stdout.write(line)
        m = LINE.match(line)
        if m:
            sys.stdout.write("test %s ... %s\n" % (m.group(3), VERDICT.get(m.group(1), "FAILED")))
        sys.stdout.flush()
    code = child.wait()
    ignored(argv, env)
    return code


def ignored(argv, env):
    """nextest names no test it skips as marked #[ignore], and verify says which features a run
    could not prove by libtest's `... ignored` line, so those are listed and printed as libtest
    prints them. A listing that fails prints nothing: a feature's test then reads as missing."""
    keep, skip = [], False
    for a in argv:
        if skip:
            skip = False
        elif a == "--partition":
            skip = True
        elif not a.startswith("--partition="):
            keep.append(a)
    done = subprocess.run(["cargo", "nextest", "list", "--message-format", "json", *keep],
                          env=env, capture_output=True, text=True, errors="replace")
    try:
        suites = json.loads(done.stdout)["rust-suites"]
    except (ValueError, KeyError):
        return
    for suite in suites.values():
        for name, case in suite.get("testcases", {}).items():
            if case.get("ignored"):
                sys.stdout.write("test %s ... ignored\n" % name)
    sys.stdout.flush()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
