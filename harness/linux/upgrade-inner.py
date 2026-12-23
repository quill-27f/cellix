"""Inside the Linux check's image, as dev: harness/linux/upgrade-check.sh's upgrade.

  python3 -I upgrade-inner.py <released cellix> <this build's cellix> <out>

The released Cellix, installed at ~/bin/cellix, opens ~/work/notes.txt in a tmux window; an
edit is typed and not saved, and a stand-in agent is started in the side pane's terminal. Then
~/bin/cellix is replaced by this build, as a package manager replaces it (a new file renamed
over the old, so the running server's program is gone from disk), and a window of this build
opens the folder: it reaches the old server, as a window reaches whatever version serves its
folder, and shows the edit. Then `cellix server restart`, as that window or Desktop offers. It
passes when the old server has stepped down, its process gone and never killed here; the
agent's process still runs; this build's server holds the folder; and the window shows the
edit, which isn't on disk, and the agent.
"""

import os
import shlex
import shutil
import subprocess
import sys
import time

OLD, NEW, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
HOME = os.path.expanduser("~")
BIN = os.path.join(HOME, "bin")
WORK = os.path.join(HOME, "work")
NOTES = os.path.join(WORK, "notes.txt")
TEXT = "the notes as saved\n"
EDIT = "UNSAVED EDIT "
AGENT = os.path.join(HOME, "stand-in-agent")
AGENT_PID = os.path.join(HOME, "stand-in.pid")
WAIT = 60
failures = []


def tmux(*args):
    return subprocess.run(["tmux", *args], capture_output=True, text=True)


def screen(name):
    return tmux("capture-pane", "-p", "-t", name).stdout


def keep(name, label):
    with open(os.path.join(OUT, f"{label}.txt"), "w") as f:
        f.write(screen(name))


def wait(name, words, label, seconds=WAIT):
    until = time.time() + seconds
    while time.time() < until:
        if all(w in screen(name) for w in words):
            return True
        time.sleep(0.25)
    keep(name, f"{label}-timed-out")
    print(f"{label}: never showed {words}:\n{screen(name)}")
    return False


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what)
    if not ok:
        failures.append(what)


def servers():
    """The servers of ~/work (`cellix serve`, or `workspace-broker` as older ones were started),
    by pid, with the program each runs."""
    found = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                argv = f.read().split(b"\0")
            exe = os.readlink(f"/proc/{pid}/exe")
        except OSError:
            continue
        if (len(argv) > 2 and argv[0].endswith(b"cellix")
                and argv[1] in (b"serve", b"workspace-broker") and argv[2] == WORK.encode()):
            found[int(pid)] = exe
    return found


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    # A zombie has ended.
    try:
        with open(f"/proc/{pid}/stat") as f:
            return f.read().split(")")[-1].split()[0] != "Z"
    except OSError:
        return False


def start(name, label):
    """A window on the folder, started in it, as a person starts `cellix` in their project: the
    folder a window starts in is its workspace."""
    started = tmux(
        "new-session", "-d", "-s", name, "-x", "140", "-y", "40", "-c", WORK,
        f"env SHELL=/bin/sh {BIN}/cellix notes.txt 2>{HOME}/{name}.err; "
        f"echo {shlex.quote(label + ' window ended')}; sleep 600",
    )
    if started.returncode != 0:
        print(f"tmux couldn't start the {label} window: {started.stderr}")
        sys.exit(1)


def diagnose():
    """What each Cellix process is doing, and what they wrote, for a check that failed."""
    with open(os.path.join(OUT, "diagnosis.txt"), "w") as f:
        f.write(subprocess.run(["ps", "-eo", "pid,ppid,stat,etime,args"], capture_output=True,
                               text=True).stdout)
        for pid in sorted(int(p) for p in os.listdir("/proc") if p.isdigit()):
            try:
                with open(f"/proc/{pid}/cmdline", "rb") as c:
                    argv = c.read().replace(b"\0", b" ").decode(errors="replace")
                if "cellix" not in argv:
                    continue
                f.write(f"\n== {pid} {argv}\n  exe {os.readlink(f'/proc/{pid}/exe')}\n")
                for task in sorted(os.listdir(f"/proc/{pid}/task")):
                    with open(f"/proc/{pid}/task/{task}/comm") as c, \
                            open(f"/proc/{pid}/task/{task}/wchan") as w:
                        f.write(f"  {task} {c.read().strip()}: {w.read().strip()}\n")
            except OSError:
                continue
        for name in ("old.err", "new.err"):
            path = os.path.join(HOME, name)
            if os.path.exists(path):
                f.write(f"\n== {name}\n" + open(path, errors="replace").read()[-4000:])
        for top, _, files in os.walk(os.path.join(HOME, ".cache", "cellix")):
            for file in files:
                if file.endswith(".log"):
                    path = os.path.join(top, file)
                    f.write(f"\n== {path}\n" + open(path, errors="replace").read()[-4000:])


os.makedirs(BIN, exist_ok=True)
os.makedirs(WORK, exist_ok=True)
shutil.copy(OLD, os.path.join(BIN, "cellix"))
with open(NOTES, "w") as f:
    f.write(TEXT)
with open(AGENT, "w") as f:
    f.write(
        "#!/bin/sh\n"
        f"echo $$ > {AGENT_PID}\n"
        "printf 'stand-in agent ready\\n'\n"
        f"exec cat >> {HOME}/stand-in.heard\n"
    )
os.chmod(AGENT, 0o755)
print(subprocess.run([os.path.join(BIN, "cellix"), "--version"], capture_output=True,
                     text=True).stdout.strip(), "serves first")

# The released Cellix, with an unsaved edit and an agent running.
start("old", "the released")
if not wait("old", ["the notes as saved"], "old-open"):
    sys.exit(1)
tmux("send-keys", "-t", "old", "-l", EDIT)
if not wait("old", [EDIT + "the notes"], "old-edit"):
    sys.exit(1)
tmux("send-keys", "-t", "old", "C-j")
time.sleep(2)
tmux("send-keys", "-t", "old", "-l", AGENT)
tmux("send-keys", "-t", "old", "Enter")
if not wait("old", ["stand-in agent ready"], "old-agent"):
    sys.exit(1)
keep("old", "1-released-with-edit-and-agent")
old = servers()
check(len(old) == 1, f"the released Cellix runs one server: {old}")
old_pid = next(iter(old), None)
with open(AGENT_PID) as f:
    agent_pid = int(f.read())
check(alive(agent_pid), f"the stand-in agent runs, process {agent_pid}")

# The upgrade: a new file renamed over the old, as a package manager does.
shutil.copy(NEW, os.path.join(BIN, "cellix.new"))
os.rename(os.path.join(BIN, "cellix.new"), os.path.join(BIN, "cellix"))
print(subprocess.run([os.path.join(BIN, "cellix"), "--version"], capture_output=True,
                     text=True).stdout.strip(), "is installed now")
if old_pid is not None:
    check(old.get(old_pid, "") != "" and os.readlink(f"/proc/{old_pid}/exe").endswith(
        " (deleted)"), "the old server's program is gone from disk")

# A window of this build opens the folder, and reaches the old server.
start("new", "this build's")
shown = wait("new", [EDIT + "the notes"], "new-edit-old-server", seconds=60)
check(shown, "this build's window shows the old server's workspace, the edit in it")
keep("new", "2-this-build-on-the-released-server")
check(old_pid is not None and alive(old_pid), "the old server serves it until it's restarted")

# The restart that window or Desktop offers.
restarted = subprocess.run(
    [os.path.join(BIN, "cellix"), "server", "restart", "--", WORK],
    capture_output=True, text=True, timeout=120,
)
print("server restart:", restarted.returncode, restarted.stdout + restarted.stderr)
check(restarted.returncode == 0, "cellix server restart succeeded")
shown = wait("new", [EDIT + "the notes"], "new-edit", seconds=90)
check(shown, "this build's window shows the unsaved edit, from the new server")
until = time.time() + 30
while old_pid is not None and alive(old_pid) and time.time() < until:
    time.sleep(0.25)
check(old_pid is not None and not alive(old_pid), f"the old server {old_pid} stepped down")
now = servers()
check(
    len(now) == 1 and old_pid not in now
    and not next(iter(now.values()), " (deleted)").endswith(" (deleted)"),
    f"this build's server holds the folder: {now}",
)
check(alive(agent_pid), f"the stand-in agent still runs, process {agent_pid}")
with open(NOTES) as f:
    check(f.read() == TEXT, "the edit isn't on disk: it's kept unsaved")
agent_shown = wait("new", ["stand-in agent ready"], "new-agent", seconds=30)
check(agent_shown, "this build's window shows the agent")
listed = subprocess.run(
    [os.path.join(BIN, "cellix"), "agent", "ls"], capture_output=True, text=True, cwd=WORK
)
print("cellix agent ls:\n" + listed.stdout + listed.stderr)
keep("new", "3-this-build-after-the-restart")
keep("old", "4-the-released-window-after")

if failures:
    diagnose()

# Done: stopped by the person's word, then anything left ended.
stopped = subprocess.run(
    [os.path.join(BIN, "cellix"), "server", "stop", "--yes", WORK],
    capture_output=True, text=True,
)
print("server stop:", stopped.returncode, stopped.stdout + stopped.stderr)
tmux("kill-server")
if failures:
    print("FAIL:", "; ".join(failures))
    sys.exit(1)
print("PASS")
