#!/usr/bin/env python3
"""Inside a Linux login: Cellix in a terminal on a folder, as a person runs it over SSH,
with a program held in its side pane. Prints what it started, then waits to be logged out.

    window.py <cellix> <folder> <mark>          start: Cellix, then a held `sleep <mark>`
    window.py <cellix> <folder> <mark> attach   a new Cellix on the folder; says whether the
                                                held program is listed there, and ends
"""
import json, os, pty, select, subprocess, sys, time

cellix, folder, mark = sys.argv[1:4]
attach = len(sys.argv) > 4 and sys.argv[4] == "attach"
os.chdir(folder)


def cli(*words, timeout=60):
    return subprocess.run([cellix, *words], capture_output=True, text=True, timeout=timeout)


def cgroup(pid):
    try:
        with open(f"/proc/{pid}/cgroup") as f:
            return f.read().strip().split("::")[-1]
    except OSError:
        return "gone"


pid, fd = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm-256color"
    os.execv(cellix, [cellix, "hello.txt"])


def pump(seconds):
    until = time.time() + seconds
    while time.time() < until:
        ready, _, _ = select.select([fd], [], [], 0.1)
        if ready:
            try:
                os.read(fd, 65536)
            except OSError:
                return


until = time.time() + 40
while cli("agent", "ls").returncode != 0:
    pump(0.5)
    if time.time() > until:
        print(json.dumps({"error": "Cellix's window never answered"}), flush=True)
        sys.exit(1)

if attach:
    listed = cli("agent", "ls").stdout
    print(json.dumps({"listed": "held" in listed, "agents": listed[-400:]}), flush=True)
    cli("agent", "stop", "held")
    os.kill(pid, 15)
    sys.exit(0)

started = cli("agent", "run", "--name", "held", "sh", "-c", f"echo held-up; exec sleep {mark}", timeout=90)
held = None
for _ in range(100):
    found = subprocess.run(["pgrep", "-f", f"^sleep {mark}$"], capture_output=True, text=True).stdout.split()
    if found:
        held = int(found[0])
        break
    pump(0.2)
hosts = subprocess.run(["pgrep", "-f", "cellix session-host"], capture_output=True, text=True).stdout.split()
print(json.dumps({
    "run": started.returncode,
    "said": (started.stdout + started.stderr).strip()[-300:],
    "held": held,
    "held_cgroup": cgroup(held) if held else None,
    "window_cgroup": cgroup(pid),
    "host_cgroups": [cgroup(h) for h in hosts],
}), flush=True)
# Stay logged in, with the window up, until the session is ended from outside.
while True:
    pump(5)
