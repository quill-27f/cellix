#!/usr/bin/env python3
"""The checks a person made by hand before a release, made on the real apps: Ghostty, and
the packaged Cellix Desktop. Windows open and take focus, and what the person types meanwhile
lands in them, so this runs only when asked (`harness/x hand`), through the guard's --gpu.

    hand.py <cellix> <Desktop.app> <out folder> [check...]

    ghostty-force-quit    an agent held in Ghostty's Cellix lives through Ghostty's Force Quit
                          (SIGKILL), and the next Cellix on the folder shows it again
    ghostty-quit          the same through Cmd+Q, which takes the app's whole process family
    browser-socket        two Ghostty windows on one folder share the server's socket. In
                          local mode the newer takes it over. In both cases the older
                          answers terminal-browser within 10 s of the newer quitting.
    desktop-keep-running  Desktop's Cmd+Q asks; Keep Running leaves the agent running, the
                          next launch reopens the workspace attached, Stop and Quit ends it
    desktop-drag          two workspaces split side by side; a held drag of the divider moves
                          it to where the pointer let go
    desktop-pointer       the system's pointer is the hand over a sidebar row and a file row, the
                          bar over an agent's words and the hand there with Ctrl or Cmd; Ctrl+click
                          and Cmd+click open the file it names, a right press gives the menu; in
                          Desktop's shell panel Cmd+click opens a path:line at its line

    desktop-loading-line    a page whose server stalls half way: the address field's loading line
                          stays inside its straight part, with a picture (0.39.2); and a
                          new empty tab shows Reload, no line
    desktop-extension-link  the browser's Extensions panel beside a workspace: a click in "Paste an
                          extension link", typing, Cmd+V and Enter land in the box, and after
                          Escape a typed letter reaches the workspace's file (0.39.2)

Every check runs on a throwaway project, home, cache and TMPDIR under /tmp, so nothing of the
person's (their Cellix settings, their Desktop's workspaces, their sockets) is read or changed.
Each writes pictures and a line of what it saw to the out folder, and `report.txt` there has
every check's result. Exit 0 when all passed, 1 when one failed, 3 when one couldn't be run.

macOS lets a process drive another app only if the person trusts it (Accessibility, and Screen
Recording for pictures). When this one isn't trusted it runs itself again in a Ghostty window
of its own, which is, where the person has given Ghostty those rights, and reports from there.
"""
import json, os, random, re, shutil, signal, socket, subprocess, sys, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
GHOSTTY = "/Applications/Ghostty.app"
CHECKS = ["ghostty-force-quit", "ghostty-quit", "browser-socket", "desktop-keep-running", "desktop-drag",
          "desktop-pointer", "desktop-loading-line", "desktop-extension-link"]


def usage():
    print(__doc__.strip())
    sys.exit(2)


args = [a for a in sys.argv[1:] if not a.startswith("--")]
flags = [a for a in sys.argv[1:] if a.startswith("--")]
if len(args) < 3:
    usage()
cellix, desktop_app, out = os.path.abspath(args[0]), os.path.abspath(args[1]), os.path.abspath(args[2])
chosen = args[3:] or CHECKS
for c in chosen:
    if c not in CHECKS:
        print(f"hand: no check called {c}; there are {', '.join(CHECKS)}")
        sys.exit(2)
os.makedirs(out, exist_ok=True)
inside = "--inside" in flags


def log(*words):
    print(*words, flush=True)
    with open(f"{out}/hand.log", "a") as f:
        print(time.strftime("%H:%M:%S"), *words, file=f)


# The helper that presses and drags, built from drive.swift when it's newer than the build.
DRIVE = f"{out}/drive"
source = f"{here}/drive.swift"
if not os.path.exists(DRIVE) or os.path.getmtime(DRIVE) < os.path.getmtime(source):
    built = subprocess.run(["swiftc", "-O", "-o", DRIVE, source], capture_output=True, text=True)
    if built.returncode:
        print("hand: drive.swift didn't build:\n" + built.stderr)
        sys.exit(3)


# A check that types or presses sets this to the app's pid: every key, typed word, click and drag
# then first makes sure that app is in front, and the check stops, rather than send it to
# another app, when it isn't.
holding = None


def drive(*words, check=True):
    if holding and words and words[0] in ("key", "type", "click", "drag", "press", "move"):
        ahead = subprocess.run([DRIVE, "frontmost"], capture_output=True, text=True).stdout.strip()
        if ahead != str(holding):
            subprocess.run([DRIVE, "front", str(holding)], capture_output=True, text=True)
            time.sleep(0.4)
            ahead = subprocess.run([DRIVE, "frontmost"], capture_output=True, text=True).stdout.strip()
        if ahead != str(holding):
            raise Failure(f"stopped before `{words[0]}`: another app (pid {ahead}) is in front of "
                          f"the one under test (pid {holding}), so nothing was sent")
    done = subprocess.run([DRIVE, *map(str, words)], capture_output=True, text=True, timeout=60)
    if check and done.returncode:
        raise Failure(f"drive {' '.join(map(str, words))}: {done.stderr.strip()}")
    return done.stdout.strip()


def pids(name):
    found = subprocess.run(["pgrep", "-x", name], capture_output=True, text=True).stdout.split()
    return {int(p) for p in found}


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    # A zombie still answers kill(0); ps says it's gone.
    state = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout
    return bool(state.strip()) and not state.strip().startswith("Z")


ax, post, capture = (w == "true" for w in drive("trusted").split())
if not (ax and post) and not inside and "--trial" not in flags:
    # Run again where macOS trusts the hands: a Ghostty window, which hands its rights on.
    report = f"{out}/report.txt"
    if os.path.exists(report):
        os.unlink(report)
    log("hand: not trusted to drive apps here; running inside a Ghostty window")
    command = [sys.executable, "-I", os.path.abspath(__file__), cellix, desktop_app, out, *chosen, "--inside"]
    # What it prints goes to inner.log: its window closes with it.
    before = pids("ghostty")
    # A script, since Ghostty joins what follows -e into one line for a shell.
    import shlex
    with open(f"{out}/inner.sh", "w") as f:
        f.write(f"exec {shlex.join(command)} > {shlex.quote(out + '/inner.log')} 2>&1\n")
    subprocess.run(["open", "-na", GHOSTTY, "--args", "--quit-after-last-window-closed=true",
                    "--confirm-close-surface=false", 
                    "-e", "/bin/sh", f"{out}/inner.sh"])
    time.sleep(3)
    driver = pids("ghostty") - before
    until = time.time() + 60 * 25
    while time.time() < until and not os.path.exists(report) and any(alive(p) for p in driver):
        time.sleep(2)
    for p in driver:
        if alive(p):
            os.kill(p, signal.SIGTERM)
    if not os.path.exists(report):
        print("hand: the run in Ghostty never reported; its output:")
        if os.path.exists(f"{out}/inner.log"):
            print(open(f"{out}/inner.log").read()[-3000:])
        sys.exit(3)
    with open(report) as f:
        text = f.read()
    print(text, end="")
    sys.exit(1 if "FAILED" in text else 3 if "NOT RUN" in text else 0)


class Failure(Exception):
    pass


class NotRun(Exception):
    pass


def wait(what, done, seconds=30, every=0.25):
    until = time.time() + seconds
    while time.time() < until:
        value = done()
        if value:
            return value
        time.sleep(every)
    raise Failure(f"timed out after {seconds} s: {what}")


class Scratch:
    """A project, home, cache and TMPDIR of the check's own, under /tmp: a socket's path has
    to fit in about a hundred bytes. Removed with whatever was left running in it."""

    def __init__(self, name, folders=("project",)):
        self.name = name
        self.root = tempfile.mkdtemp(prefix="cxh", dir="/tmp")
        self.projects = []
        for folder in folders:
            path = f"{self.root}/{folder}"
            os.makedirs(path)
            with open(f"{path}/hello.txt", "w") as f:
                f.write(f"hello from {folder}\n")
            self.projects.append(path)
        self.project = self.projects[0]
        self.home, self.cache, self.tmp = (f"{self.root}/{d}" for d in "hct")
        for d in (self.home, self.cache, self.tmp):
            os.makedirs(d, mode=0o700)
        self.mark = str(random.randint(70000, 79999))
        self.env = {
            "HOME": self.home,
            "XDG_CACHE_HOME": self.cache,
            "TMPDIR": self.tmp,
            "SHELL": "/bin/sh",
            "PATH": f"{os.path.dirname(cellix)}:/usr/bin:/bin:/usr/sbin:/sbin",
            "CELLIX_CURSOR_BLINK": "0",
            "TERM": "xterm-256color",
        }
        self.started = []

    def cli(self, *words, binary=None, cwd=None, timeout=60):
        env = {**self.env}
        return subprocess.run([binary or cellix, *words], cwd=cwd or self.project, env=env,
                              capture_output=True, text=True, timeout=timeout)

    def held(self, binary=None, cwd=None):
        """Starts a program in the window's side pane that holds on, as an agent does, and
        waits until it runs. Its pid."""
        program = f"echo held-up; exec sleep {self.mark}"
        started = self.cli("agent", "run", "--name", "held", "sh", "-c", program,
                           binary=binary, cwd=cwd, timeout=90)
        log(f"{self.name}: agent run: {started.returncode} {started.stdout.strip()} {started.stderr.strip()}")
        return wait("the held program to run", self.held_pid, 30)

    def held_pid(self):
        found = subprocess.run(["pgrep", "-f", f"sleep {self.mark}$"], capture_output=True, text=True)
        return int(found.stdout.split()[0]) if found.stdout.split() else None

    def window_up(self, binary=None, cwd=None):
        return wait("Cellix's window on the folder", lambda: self.cli("agent", "ls", binary=binary, cwd=cwd).returncode == 0, 40, 0.5)

    def ghostty(self, cwd=None):
        """A Ghostty of its own, as the Dock starts one, running Cellix on the project. Its pid."""
        before = pids("ghostty")
        env = [f"{k}={v}" for k, v in self.env.items()]
        subprocess.run(["open", "-na", GHOSTTY, "--args", "--quit-after-last-window-closed=true",
                        "--confirm-close-surface=false",
                        f"--working-directory={cwd or self.project}",
                        "-e", "/usr/bin/env", *env, cellix, "hello.txt"], check=True)
        pid = wait("Ghostty to start", lambda: next(iter(pids("ghostty") - before), None), 20)
        self.started.append(pid)
        return pid

    def desktop(self):
        """The packaged Desktop with this home, so its workspaces are this check's. Its pid.
        A Desktop binary built here (HAND_DESKTOP=desktop/target/debug/cellix-desktop) starts
        as it is, and runs the CLI on this check's PATH."""
        before = pids("cellix-desktop")
        if os.path.isfile(desktop_app):
            subprocess.Popen([desktop_app], env={**self.env, "USER": os.environ.get("USER", "")},
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
            pid = wait("Desktop to start", lambda: next(iter(pids("cellix-desktop") - before), None), 20)
            self.started.append(pid)
            return pid
        env = []
        for k in ("HOME", "XDG_CACHE_HOME", "TMPDIR"):
            env += ["--env", f"{k}={self.env[k]}"]
        subprocess.run(["open", "-na", desktop_app, *env], check=True)
        pid = wait("Desktop to start", lambda: next(iter(pids("cellix-desktop") - before), None), 20)
        self.started.append(pid)
        return pid

    def shot(self, pid, label):
        if capture:
            done = subprocess.run([DRIVE, "shot", str(pid), f"{out}/{self.name}-{label}.png"],
                                  capture_output=True, text=True, timeout=60)
            if done.returncode:
                log(f"{self.name}: no picture of {label}: {done.stderr.strip()}")

    def reattached(self):
        """A fresh Cellix on the folder, in a terminal with no window, shows the held tab."""
        screen = f"{self.root}/screen.txt"
        script = f"{self.root}/script.json"
        with open(script, "w") as f:
            json.dump([["until", "held", 40], ["shot", f"{out}/{self.name}-after.png"]], f)
        env = {**os.environ, **self.env, "CELLIX_SCREEN_TEXT": screen, "TERM_SIZE": "140x40"}
        done = subprocess.run([sys.executable, "-I", f"{here}/term.py", script, cellix, "hello.txt"],
                              cwd=self.project, env=env, capture_output=True, text=True, timeout=120)
        return done.returncode == 0

    def close(self):
        for pid in self.started:
            if alive(pid):
                os.kill(pid, signal.SIGKILL)
        subprocess.run(["pkill", "-f", f"sleep {self.mark}$"])
        subprocess.run(["pkill", "-f", self.root])
        shutil.rmtree(self.root, ignore_errors=True)


def quit_app(pid, seconds=8):
    """Cmd+Q, as a person presses it, where the hands are trusted; then, if the app is still
    there, the Dock's Quit, which AppKit takes the same way. Says which ended it."""
    if post:
        drive("key", pid, "cmd+q")
        until = time.time() + seconds
        while time.time() < until:
            if not alive(pid):
                return "Cmd+Q"
            time.sleep(0.25)
        log(f"Cmd+Q left {pid} running; the Dock's Quit next")
    drive("quit", pid)
    return "the Dock's Quit"


def ask_quit(pid, answer):
    """Cmd+Q to Desktop, which asks before it quits: waits for the answer offered."""
    drive("key", pid, "cmd+q")
    if not drive("find", pid, answer, check=False):
        log(f"Cmd+Q brought no {answer}; the Dock's Quit next")
        drive("quit", pid)
        drive("find", pid, answer)


def screen(name):
    """The whole screen, for a check that went otherwise than it should."""
    if capture:
        subprocess.run(["screencapture", "-x", f"{out}/{name}-screen.png"], timeout=30)


def ghostty_quit(force):
    s = Scratch("ghostty-force-quit" if force else "ghostty-quit")
    try:
        pid = s.ghostty()
        s.window_up()
        held = s.held()
        s.shot(pid, "before")
        if force:
            os.kill(pid, signal.SIGKILL)
        else:
            how = quit_app(pid)
        wait("Ghostty to end", lambda: not alive(pid), 20)
        time.sleep(3)
        if not alive(held):
            raise Failure(f"the held program ({held}) ended with Ghostty")
        if not s.reattached():
            raise Failure("the next Cellix on the folder didn't show the held agent")
        if s.held_pid() != held:
            raise Failure("the held program was started again rather than kept")
        return f"held program {held} lived through Ghostty's {'Force Quit' if force else how}, and the next Cellix showed it"
    finally:
        s.close()


def browser_socket():
    return " / ".join(browser_windows(mode) for mode in ("process", "local"))


def browser_windows(mode):
    s = Scratch("browser-socket")
    s.env["CELLIX_SERVER"] = mode
    try:
        def clients(count):
            listed = s.cli("server", "ls", "--json", s.project)
            if listed.returncode:
                return False
            rows = json.loads(listed.stdout)
            return len(rows) == 1 and rows[0].get("windows") == count

        def path():
            for folder in os.listdir(s.tmp):
                if folder.startswith("cellix-") and "tiles" not in folder:
                    for name in os.listdir(f"{s.tmp}/{folder}"):
                        if name.endswith(".browser.sock"):
                            return f"{s.tmp}/{folder}/{name}"
            return None

        def hello(where):
            try:
                with socket.socket(socket.AF_UNIX) as c:
                    c.settimeout(5)
                    c.connect(where)
                    c.sendall(b'{"id":1,"method":"hello"}\n')
                    return b"cellix" in c.recv(4096)
            except OSError:
                return False

        older = s.ghostty()
        where = wait("the older window's socket", path, 40)
        first = os.lstat(where).st_ino
        wait("the older window to answer", lambda: hello(where), 20)
        newer = s.ghostty()
        if mode == "process":
            # One workspace server owns this socket across both attachments.
            wait("both Ghostty windows to attach to one server", lambda: clients(2), 40)
            if os.lstat(where).st_ino != first:
                raise Failure("the second attachment replaced the server's socket")
        else:
            wait("the newer window to take the socket", lambda: os.path.exists(where) and os.lstat(where).st_ino != first, 40)
        wait("the socket to answer with two windows open", lambda: hello(where), 10)
        quit_app(newer)
        wait("the newer Ghostty to end", lambda: not alive(newer), 20)
        gone = time.time()
        try:
            wait("the older window to answer again", lambda: hello(where), 10)
        except Failure:
            # Whether the newer window's file was left behind (it ended without removing it,
            # and the older leaves a file that isn't its own) or none is there.
            left = os.path.exists(where) and os.lstat(where).st_ino != first
            raise Failure("the older window didn't answer within 10 s of the newer quitting; "
                          + ("the newer window's socket file is still there, with nothing listening"
                             if left else "no socket file is there"))
        took = time.time() - gone
        if not alive(older) or took > 10:
            raise Failure(f"{mode}: no live older window with a reply within 10 seconds")
        if mode == "process":
            wait("only the older client to remain", lambda: clients(1), 10)
            if os.lstat(where).st_ino != first:
                raise Failure("the server socket changed when a client left")
        s.shot(older, mode + "-older")
        quit_app(older)
        return f"{mode}: the older window answered {took:.1f} s after the newer quit"
    finally:
        s.close()


def desktop_config(s, names):
    folder = f"{s.home}/Library/Application Support/dev.Cellix.Cellix-Desktop"
    os.makedirs(folder)
    marks = [{"name": name, "space": "Personal", "kind": "Local", "directory": path, "host": ""}
             for name, path in zip(names, s.projects)]
    with open(f"{folder}/desktop.json", "w") as f:
        json.dump({"notify": False, "disable_updates": True, "spaces": ["Personal"], "bookmarks": marks}, f)
    return f"{folder}/desktop.json"


def need_hands():
    if not (ax and post):
        raise NotRun("needs Accessibility for the terminal this runs in (System Settings, Privacy & Security)")
    if drive("locked") == "true":
        raise NotRun("the screen is locked, so Desktop's windows can't be seen or pressed")


def visible(pid, text, *, rightmost=False):
    """A painted label, including custom rows which have no AX press action."""
    matches = []
    for line in drive("read", pid).splitlines():
        box, words = line.split("|", 1)
        if text in words:
            x, y, w, h = map(float, box.split())
            at = words.index(text) + len(text) / 2
            matches.append((x + w * at / len(words), y + h / 2))
    if matches:
        return max(matches) if rightmost else matches[0]


def click_text(pid, text, *, rightmost=False):
    drive("front", pid)
    wait("Desktop in front", lambda: drive("frontmost") == str(pid), 5)
    at = wait(text, lambda: visible(pid, text, rightmost=rightmost), 25, 0.4)
    if drive("frontmost") != str(pid):
        raise Failure(f"another window is in front of {text}")
    log(f"click {text!r} at {at}")
    drive("click", *at)


def desktop_keep_running():
    need_hands()
    s = Scratch("desktop-keep-running")
    bundled = f"{desktop_app}/Contents/MacOS/cellix"
    try:
        config = desktop_config(s, ["Hand check"])
        pid = s.desktop()
        drive("window", pid)
        click_text(pid, "Hand check")
        s.window_up(binary=bundled)
        held = s.held(binary=bundled)
        s.shot(pid, "open")
        ask_quit(pid, "Keep Running")
        s.shot(pid, "asks")
        drive("press", pid, "Keep Running")
        wait("Desktop to end after Keep Running", lambda: not alive(pid), 20)
        time.sleep(2)
        if not alive(held):
            raise Failure("Keep Running, yet the held program ended")
        with open(config) as f:
            saved = json.load(f)
        if not saved.get("kept"):
            raise Failure(f"Desktop didn't note it kept its workspaces: {saved}")
        again = s.desktop()
        drive("window", again)
        listed = wait("the reopened Desktop to attach the workspace",
                      lambda: "held" in s.cli("agent", "ls", binary=bundled).stdout, 40, 0.5)
        s.shot(again, "reopened")
        if s.held_pid() != held:
            raise Failure("the reopened Desktop started the program again")
        ask_quit(again, "Stop and Quit")
        drive("press", again, "Stop and Quit")
        wait("Desktop to end after Stop and Quit", lambda: not alive(again), 20)
        wait("Stop and Quit to end the held program", lambda: not alive(held), 15)
        return f"held program {held} kept through Cmd+Q and Keep Running, reattached on the next launch ({bool(listed)}), ended by Stop and Quit"
    finally:
        s.close()


def desktop_drag():
    global holding
    need_hands()
    s = Scratch("desktop-drag", ("left", "right"))
    bundled = f"{desktop_app}/Contents/MacOS/cellix"
    try:
        desktop_config(s, ["Left check", "Right check"])
        pid = s.desktop()
        drive("window", pid)
        holding = pid
        click_text(pid, "Left check")
        s.window_up(binary=bundled, cwd=s.projects[0])
        click_text(pid, "Right check")
        s.window_up(binary=bundled, cwd=s.projects[1])
        drive("press", pid, "Split options")
        wait("the split menu beside Right check", lambda: visible(pid, "Beside Right check"), 10)
        click_text(pid, "Left check", rightmost=True)
        time.sleep(1.5)

        def divider():
            # The sidebar's edge can be dragged too. The workspace divider
            # is to its right.
            handles = []
            for line in drive("said", pid).splitlines():
                parts = line.split("|")[0].split()
                if len(parts) == 5:
                    x, y, w, h = map(int, parts[1:])
                    if 4 <= w <= 8 and h > 150:
                        handles.append((x, y, w, h))
            return max(handles, default=None)

        x, y, w, h = wait("the split's divider", divider, 15, 0.5)
        log(f"{s.name}: divider {x} {y} {w} {h}")
        s.shot(pid, "before")
        start = (x + w / 2, y + h / 2)
        target = (start[0] - 160, start[1])
        drive("drag", start[0], start[1], target[0], target[1], 400)
        time.sleep(0.2)
        log(f"{s.name}: after drag {divider()}")
        s.shot(pid, "released")
        moved = wait("the divider to stand where the pointer let go",
                     lambda: (d := divider()) and abs(d[0] + d[2] / 2 - target[0]) <= 6 and d, 3, 0.1)
        s.shot(pid, "after")
        s.held(binary=bundled, cwd=s.projects[0])
        ask_quit(pid, "Stop and Quit")
        drive("press", pid, "Stop and Quit")
        return f"divider dragged from x {start[0]:.0f} to {target[0]:.0f}; it stands at {moved[0] + moved[2] / 2:.0f}"
    finally:
        holding = None
        s.close()


def desktop_pointer():
    global holding
    need_hands()
    if not capture:
        raise NotRun("needs Screen Recording for the terminal this runs in, to read Cellix's words")
    s = Scratch("desktop-pointer")
    bundled = cellix if os.path.isfile(desktop_app) else f"{desktop_app}/Contents/MacOS/cellix"
    try:
        os.makedirs(f"{s.project}/docs")
        for path, words in (("docs/plan.md", "# Plan\nplant the rows\n"),
                            ("report.md", "# Report\ncounted baskets\n")):
            with open(f"{s.project}/{path}", "w") as f:
                f.write(words)
        desktop_config(s, ["Pointer check"])
        pid = s.desktop()
        drive("window", pid)
        holding = pid
        seen = []

        def shape(what, want, at, *held):
            drive("move", *at, *held)
            # The server's answer comes back over the link, and the pointer changes after it.
            got = None
            until = time.time() + 3
            while time.time() < until:
                got = drive("cursor")
                if got == want:
                    break
                time.sleep(0.1)
            seen.append(f"{what}: {got}" + ("" if got == want else f" (WANTED {want})"))
            if got != want:
                s.shot(pid, what.replace(" ", "-").replace("'", ""))

        def label(text):
            """The middle of a line read that is just `text`, as a tab's label is."""
            for said in drive("read", pid).splitlines():
                box, words = said.split("|", 1)
                # A tab's icon, or the + after the last tab, can be read as a mark beside it.
                said = words.strip()
                if text in said.split() and len(said) <= len(text) + 9:
                    x, y, w, h = map(float, box.split())
                    at = said.index(text) + len(text) / 2
                    return (x + w * at / len(said), y + h / 2)
            return None

        def word(text, line=None):
            """The middle of `text` on the first line read that has `line` (or `text`), and not
            in the status bar's note of the command that started the stand-in."""
            for said in drive("read", pid).splitlines():
                box, words = said.split("|", 1)
                if (line or text) in words and text in words and "echo" not in words:
                    x, y, w, h = map(float, box.split())
                    at = words.index(text) + len(text) / 2
                    return (x + w * at / len(words), y + h / 2)
            return None

        def opened(what, text):
            try:
                wait(what, lambda: word(text), 15, 0.5)
            except Failure:
                s.shot(pid, "not-" + text.replace(" ", "-"))
                raise Failure(f"timed out: {what}; the pointer: {'; '.join(seen)}")

        row = wait("Desktop's window with the workspace's row", lambda: word("Pointer check"), 40, 0.5)
        drive("front", pid)
        time.sleep(0.5)
        shape("a bookmark's row", "hand", row)
        drive("click", *row)
        s.window_up(binary=bundled)
        hello = wait("hello.txt in the explorer", lambda: word("hello.txt"), 30, 0.5)
        shape("a file row", "hand", hello)
        script = f"echo 'Write(docs/plan.md)'; echo 'Wrote 2 lines to report.md'; exec sleep {s.mark}"
        s.cli("agent", "run", "--name", "stand-in", "sh", "-c", script, binary=bundled, timeout=90)
        # The stand-in runs in the side pane, which may be closed: All Commands opens it.
        try:
            plan = wait("the agent's path", lambda: word("docs/plan.md", "Write("), 8, 0.5)
        except Failure:
            drive("key", pid, "ctrl+shift+p")
            time.sleep(0.6)
            drive("type", pid, "Toggle Side Pane")
            time.sleep(0.6)
            drive("key", pid, "return")
            try:
                tab = wait("the stand-in's tab", lambda: label("stand-in"), 10, 0.5)
            except Failure:
                log(f"{s.name}: read:\n" + drive("read", pid))
                raise
            drive("click", *tab)
            # The tab shortcut's tooltip otherwise covers the first path.
            drive("move", *row)
            try:
                plan = wait("the agent's path", lambda: word("docs/plan.md", "Write("), 20, 0.5)
            except Failure:
                s.shot(pid, "agent-hidden")
                raise
        s.shot(pid, "agent")
        shape("an agent's path", "ibeam", plan)
        shape("an agent's path with Ctrl", "hand", plan, "ctrl")
        drive("click", *plan, "ctrl")
        opened("Ctrl+click to open docs/plan.md", "plant the rows")
        report = wait("report.md", lambda: word("report.md", "Wrote"), 15, 0.5)
        shape("an agent's path with Cmd", "hand", report, "cmd")
        drive("click", *report, "cmd")
        opened("Cmd+click to open report.md", "counted baskets")
        drive("click", *plan, "right")
        opened("a right press to give the path's menu", "Copy Path")
        s.shot(pid, "menu")
        drive("key", pid, "escape")
        # Desktop's own shell panel: a path it prints with its line opens there with Cmd+click.
        drive("key", pid, "ctrl+`")
        time.sleep(1.5)
        drive("type", pid, "echo 'see docs/plan.md:2 now'")
        drive("key", pid, "return")
        at_line = wait("the shell panel's path", lambda: word("docs/plan.md:2", "see"), 15, 0.5)
        shape("the shell panel's path with Cmd", "hand", at_line, "cmd")
        drive("click", *at_line, "cmd")
        opened("Cmd+click in the shell panel to open docs/plan.md at line 2", "Ln 2,")
        s.shot(pid, "shell-panel")
        ask_quit(pid, "Stop and Quit")
        drive("press", pid, "Stop and Quit")
        if any("WANTED" in said for said in seen):
            raise Failure("the pointer: " + "; ".join(seen))
        return "; ".join(seen) + ("; Ctrl+click and Cmd+click opened the files, a right press gave "
                                  "the menu, Cmd+click in the shell panel opened docs/plan.md at line 2")
    finally:
        holding = None
        s.close()


def desktop_loading_line():
    global holding
    need_hands()
    if not capture:
        raise NotRun("needs Screen Recording for the terminal this runs in, to picture the page")
    import socket as sk, threading
    server = sk.socket()
    server.bind(("127.0.0.1", 0))
    server.listen(4)
    port = server.getsockname()[1]
    stop = threading.Event()
    waiting = threading.Event()

    def respond(conn):
        # A browser can open a speculative connection before sending the
        # request on another. Never block accept on the first connection.
        with conn:
            try:
                conn.settimeout(5)
                request = conn.recv(4096)
                if not request:
                    return
                if request.startswith(b"GET /waiting "):
                    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 1000\r\n\r\n\x89PNG")
                    waiting.set()
                    stop.wait(40)
                else:
                    body = b'<!doctype html><title>Half loaded</title><h1>Half loaded</h1><img src="/waiting">'
                    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n"
                                 + b"Content-Length: %d\r\n\r\n" % len(body) + body)
            except OSError:
                pass

    def serve():
        # A page that never finishes: the headers and the first words, then silence.
        server.settimeout(0.5)
        while not stop.is_set():
            try:
                conn, _ = server.accept()
            except OSError:
                continue
            threading.Thread(target=respond, args=(conn,), daemon=True).start()

    threading.Thread(target=serve, daemon=True).start()
    s = Scratch("desktop-loading-line")
    bundled = cellix if os.path.isfile(desktop_app) else f"{desktop_app}/Contents/MacOS/cellix"
    try:
        desktop_config(s, ["Loading check"])
        pid = s.desktop()
        drive("window", pid)
        holding = pid
        for said in range(60):
            found = [l for l in drive("read", pid).splitlines() if "Loading check" in l]
            if found:
                box, words = found[0].split("|", 1)
                x, y, w, h = map(float, box.split())
                drive("front", pid)
                drive("click", x + w * (words.index("Loading check") + 6) / len(words), y + h / 2)
                break
            time.sleep(0.5)
        else:
            raise Failure("no row for the workspace")
        s.window_up(binary=bundled)
        drive("key", pid, "cmd+shift+b")
        time.sleep(2.0)
        s.shot(pid, "empty-tab")
        click_text(pid, "Enter a page address")
        drive("type", pid, f"http://127.0.0.1:{port}/")
        drive("key", pid, "return")
        wait("the browser to ask for the stalled image", waiting.is_set, 15)
        wait("the page's first words", lambda: visible(pid, "Half loaded"), 10)
        s.shot(pid, "half-loaded")
        s.held(binary=bundled)
        ask_quit(pid, "Stop and Quit")
        drive("press", pid, "Stop and Quit")
        return f"pictures empty-tab and half-loaded in {out}; look at the address field's foot"
    finally:
        holding = None
        stop.set()
        server.close()
        s.close()


def desktop_extension_link():
    global holding
    clip = None
    need_hands()
    if not capture:
        raise NotRun("needs Screen Recording for the terminal this runs in, to read Cellix's words")
    s = Scratch("desktop-extension-link")
    bundled = cellix if os.path.isfile(desktop_app) else f"{desktop_app}/Contents/MacOS/cellix"
    try:
        desktop_config(s, ["Link check"])
        pid = s.desktop()
        drive("window", pid)
        holding = pid
        # The person's clipboard comes back whatever happens: this check pastes.
        clip = subprocess.run(["pbpaste"], capture_output=True).stdout

        def word(text):
            for said in drive("read", pid).splitlines():
                box, words = said.split("|", 1)
                if text in words:
                    x, y, w, h = map(float, box.split())
                    return (x + w * (words.index(text) + len(text) / 2) / len(words), y + h / 2)
            return None

        row = wait("the workspace's row", lambda: word("Link check"), 40, 0.5)
        drive("front", pid)
        drive("click", *row)
        s.window_up(binary=bundled)
        wait("hello.txt in the explorer", lambda: word("hello.txt"), 30, 0.5)
        drive("click", *word("hello.txt"))
        wait("the file's words in the editor", lambda: word("hello from project"), 20, 0.5)
        # The browser beside the workspace, and its Extensions panel (a real Chromium view).
        drive("key", pid, "cmd+shift+b")
        time.sleep(1.5)
        # A real click also lets the address editor see the outside press.
        x, y, w, h = map(float, drive("find", pid, "Extensions").split())
        drive("click", x + w / 2, y + h / 2)
        box = wait("the panel's link box", lambda: word("Paste an extension link"), 20, 0.5)
        # Compare with the same split layout, after the editor has resized.
        first = wait("the first line beside the panel", lambda: word("hello from project"), 8, 0.5)
        s.shot(pid, "panel")
        drive("click", *box)
        time.sleep(0.3)
        link = "https://chromewebstore.google.com/detail/x/abcdefghijklmnopabcdefghijklmnop"
        drive("type", pid, link[:40])
        try:
            def in_box():
                at = word("chromewebstore")
                return at and at[0] > box[0] - 90 and abs(at[1] - box[1]) < 12
            wait("the typed words in the box", in_box, 8, 0.5)
        except Failure:
            log(f"{s.name}: read:\n" + drive("read", pid))
            s.shot(pid, "typed-nothing")
            raise Failure("the typed URL was not inside the link box")
        s.shot(pid, "typed")
        subprocess.run(["pbcopy"], input=link[40:], text=True, env={"PATH": "/usr/bin"})
        drive("key", pid, "cmd+v")
        time.sleep(0.5)
        drive("key", pid, "return")
        time.sleep(1.0)
        s.shot(pid, "reviewed")
        # A stray Enter leaves the words visible, but on the second line.
        reviewed = wait("the first line after Review", lambda: word("hello from project"), 8, 0.5)
        log(f"{s.name}: first line before {first}, after Review {reviewed}")
        if abs(reviewed[1] - first[1]) > 4:
            raise Failure("the file's first line moved while reviewing the link")
        if word("Paste an extension link"):
            raise Failure("the link box lost its text")
        # Done gives the keys back: Escape closes the panel; a letter must then reach the
        # workspace's file, not the box or Chromium.
        drive("key", pid, "escape")
        time.sleep(0.8)
        click_text(pid, "hello from project")
        time.sleep(0.3)
        drive("type", pid, "Qz")
        try:
            wait("the letters in the workspace's file", lambda: word("Qz"), 8, 0.5)
        except Failure:
            s.shot(pid, "letters-lost")
            raise Failure("after Escape a typed letter did not reach the workspace's file")
        s.shot(pid, "after")
        s.held(binary=bundled)
        ask_quit(pid, "Stop and Quit")
        drive("press", pid, "Stop and Quit")
        return "the link box took a click, typing, a paste and Enter; after Escape a letter reached the file"
    finally:
        holding = None
        if clip is not None:
            subprocess.run(["pbcopy"], input=clip)
        s.close()


RUN = {
    "ghostty-force-quit": lambda: ghostty_quit(True),
    "ghostty-quit": lambda: ghostty_quit(False),
    "browser-socket": browser_socket,
    "desktop-keep-running": desktop_keep_running,
    "desktop-drag": desktop_drag,
    "desktop-pointer": desktop_pointer,
    "desktop-loading-line": desktop_loading_line,
    "desktop-extension-link": desktop_extension_link,
}

def trial():
    """--trial: everything a check uses, proved without a window, a key or a click: each key it
    will send is one drive knows, the helpers exist, a scratch home and a local server come up
    and go down, and the Desktop and Cellix to be run are there."""
    problems = []
    source = open(__file__).read()
    keys = sorted(set(re.findall(r'drive\("key", pid, "([^"]+)"\)', source)))
    for k in keys:
        done = subprocess.run([DRIVE, "keycheck", k], capture_output=True, text=True)
        log(f"trial: key {k}: {'ok' if done.returncode == 0 else done.stderr.strip()}")
        if done.returncode:
            problems.append(f"key {k}: {done.stderr.strip()}")
    for tool in ("pbcopy", "pbpaste", "osascript", "pgrep"):
        if not shutil.which(tool):
            problems.append(f"no {tool}")
    for path in (cellix, desktop_app if os.path.isfile(desktop_app) else f"{desktop_app}/Contents/MacOS/cellix"):
        if not os.path.exists(path):
            problems.append(f"missing {path}")
    for what in ("frontmost", "trusted", "locked"):
        done = subprocess.run([DRIVE, what], capture_output=True, text=True)
        log(f"trial: drive {what}: {done.stdout.strip() or done.stderr.strip()}")
        if done.returncode:
            problems.append(f"drive {what} failed")
    s = Scratch("trial")
    try:
        config = desktop_config(s, ["Trial check"])
        json.load(open(config))
        import socket as sk
        server = sk.socket()
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        client = sk.create_connection(server.getsockname(), timeout=2)
        client.close()
        server.close()
    except Exception as e:
        problems.append(f"scratch or server: {type(e).__name__}: {e}")
    finally:
        s.close()
    if os.path.exists(s.root):
        problems.append(f"the scratch folder {s.root} wasn't removed")
    log("trial: " + ("no problems" if not problems else "; ".join(problems)))
    with open(f"{out}/report.txt", "w") as f:
        f.write("trial: " + ("ok" if not problems else "FAILED " + "; ".join(problems)) + "\n")
    return 1 if problems else 0


if "--trial" in flags:
    sys.exit(trial())

lines = []
log(f"hand: {cellix} ({subprocess.run([cellix, '--version'], capture_output=True, text=True).stdout.strip()}), "
    f"{desktop_app}; trusted: accessibility {ax}, events {post}, pictures {capture}")
for name in chosen:
    log(f"{name}: starting")
    try:
        said = f"ok      {name}: {RUN[name]()}"
    except NotRun as e:
        said = f"NOT RUN {name}: {e}"
    except Failure as e:
        screen(name)
        said = f"FAILED  {name}: {e}"
    except Exception as e:  # a check that broke is a failure, said whole
        said = f"FAILED  {name}: {type(e).__name__}: {e}"
    log(said)
    lines.append(said)
with open(f"{out}/report.txt", "w") as f:
    f.write("\n".join(lines) + "\n")
sys.exit(1 if any(l.startswith("FAILED") for l in lines) else 3 if any(l.startswith("NOT RUN") for l in lines) else 0)
