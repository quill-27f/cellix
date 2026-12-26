"""CI proves features by the commands verify proves them by.

0.39.0 passed verify and failed CI: CI ran Desktop's tests without cli-smoke, where eight
feature tests aren't built, while `harness/x desktop` ran them with it. Desktop's commands now
live in one script, harness/desktop-test.sh, and this fails `harness/x check` when either side
stops running it, or when CI's feature proofs stop covering every passing feature between them.

    python3 -I harness/ci_parity.py [ci.yml] [harness/x]
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPT = "bash harness/desktop-test.sh"
BUILD = "cargo build --locked -p cellix --bin cellix"
NOT_WINDOWS = "if: runner.os != 'Windows'"


def jobs(ci):
    """Each job's text, by name: a key two spaces in under `jobs:`."""
    body = ci.split("\njobs:\n", 1)[1]
    parts = re.split(r"^  ([A-Za-z0-9_-]+):\s*$", body, flags=re.M)
    return dict(zip(parts[1::2], parts[2::2]))


def steps(job):
    """Each step's text: an item six spaces in."""
    return [s for s in re.split(r"^      - ", job, flags=re.M)[1:]]


def problems(ci, x):
    found = []
    task = re.search(r"^  desktop\)(.*?);;", x, re.M | re.S)
    if not task or "harness/desktop-test.sh" not in task.group(1):
        found.append("harness/x desktop doesn't run harness/desktop-test.sh")
    all_jobs = jobs(ci)
    desktop = all_jobs.get("desktop", "")
    runs = [s for s in steps(desktop) if SCRIPT in s]
    if not runs:
        found.append(f"CI's desktop job doesn't run `{SCRIPT}`, as harness/x desktop does")
    for step in runs:
        if NOT_WINDOWS not in step:
            found.append(f"CI runs `{SCRIPT}` on some systems only, not every one but Windows")
        if BUILD not in step or step.index(BUILD) > step.index(SCRIPT):
            found.append(f"CI runs `{SCRIPT}` without `{BUILD}` first: its guest tests need the CLI")
        if "tee desktop-test.log" not in step:
            found.append(f"CI's `{SCRIPT}` output isn't the log its feature proof reads")
    # Any other run of Desktop's tests is Windows', which can't build the CLI.
    for step in steps(desktop):
        if "cargo test --manifest-path desktop/Cargo.toml" in step and "runner.os == 'Windows'" not in step:
            found.append("CI's desktop job runs Desktop's tests by a command of its own, outside "
                         "harness/desktop-test.sh")
    proof = [s for s in steps(desktop) if 'select(.passes and .where == "desktop")' in s]
    if not proof or "desktop-test.log" not in proof[0] or NOT_WINDOWS not in proof[0]:
        found.append("CI's desktop job doesn't prove every Desktop feature from that log on "
                     "every system it runs the script on")
    check = all_jobs.get("check", "")
    rest = [s for s in steps(check) if 'select(.passes and .where != "desktop")' in s]
    if not rest or "test.log" not in rest[0]:
        found.append("CI's check job doesn't prove every feature but Desktop's from its log")
    if not re.search(r"^\s*- run: cargo test --workspace --no-fail-fast 2>&1 \| tee test\.log$", check, re.M):
        found.append("CI's check job doesn't log `cargo test --workspace --no-fail-fast` whole into test.log")
    for name, loop in (("check", rest[:1]), ("desktop", proof[:1])):
        if loop and "exit 1; }" in loop[0]:
            found.append(f"CI's {name} job stops at the first feature missing; name them all")
    return found


def linux_problems(inner):
    """The Linux check in Docker proves Desktop as CI does: 0.41.3 passed it and was red on
    GitHub's Linux, as it ran Desktop's tests by a command of its own, without cli-smoke."""
    code = "\n".join(line for line in inner.splitlines() if not line.lstrip().startswith("#"))
    found = []
    if SCRIPT not in code:
        found.append(f"harness/linux/check-inner.sh doesn't run `{SCRIPT}`")
    elif BUILD not in code or code.index(BUILD) > code.index(SCRIPT):
        found.append(f"harness/linux/check-inner.sh runs `{SCRIPT}` without `{BUILD}` first")
    if re.search(r"cargo test\b.*desktop/Cargo.toml", code):
        found.append("harness/linux/check-inner.sh runs Desktop's tests by a command of its own")
    return found


def main(argv):
    ci = argv[1] if len(argv) > 1 else os.path.join(ROOT, ".github/workflows/ci.yml")
    x = argv[2] if len(argv) > 2 else os.path.join(ROOT, "harness/x")
    with open(ci) as f, open(x) as g:
        found = problems(f.read(), g.read())
    with open(os.path.join(ROOT, "harness/linux/check-inner.sh")) as inner:
        found += linux_problems(inner.read())
    for problem in found:
        print(f"ci parity: {problem}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
