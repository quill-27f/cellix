#!/usr/bin/env python3
"""What the real binary costs while nothing happens, while a shell in the side pane prints,
and while shells in tabs behind it print: combined CPU for client and workspace server (or
older broker), time to the first complete frame, what it sends the terminal, and, where it
keeps them (`CELLIX_PROF`), its own counts of wakes, frames and tiles. Run by `harness/x perf`,
through the guard, against the last release when there is one.

    perf.py <candidate> [<baseline>]

Each binary runs in a headless terminal of its own, as the tour's does: it's answered as
Ghostty answers, sent no window, and given a throwaway home, cache and project, so nothing
of the person's is read or written. A case is set up, its writers are let go, it warms up for
PERF_WARMUP seconds (3) and is measured for PERF_SECONDS (10). Two rounds, the second in the
other order, so a machine getting busier halfway doesn't favour one binary. A writer that
printed less than most of what it should is a failed run: back-pressure that slowed the
program would otherwise read as a saving.

    idle      a file open, nothing happening: no frames and no bytes but the caret's blink, a
              placement each half second once its row's two looks are in the terminal
    behind    the same with the window behind another (a focus-out sent): nothing at all
    visible   a shell in the side pane printing a line in place 30 times a second
    hidden    four shells in tabs behind the one in front, each printing 60 times a second
    hidden-lines  the same four writers, with newlines rather than rewriting one row
    bare, bare-lines  four writers on bare PTYs with their output drained directly
    paper     typing, selection and scrolling with the first of four writers visible
    paper-hidden  the same interactions with all four writers behind the quiet shell
    todos-many, todos-history  opening a to-do while four hidden writers print, with
              5,000 live items or eight live items and 50,000 changes behind them

PERF_CASES picks cases, PERF_ROUNDS how many rounds, and PERF_TRACE=1 samples per-session
stages. The reports are kept in PERF_OUT (target/perf)."""
import fcntl, hashlib, json, math, os, platform, pty, re, select, shlex, shutil, signal
import struct, subprocess, sys, tempfile, termios, time
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)  # -I leaves the script's own folder out
import perf_dump
import leftovers
PRODUCER = os.path.join(HERE, "perf_producer.py")
COLS, ROWS, CW, CH = 170, 46, 17, 36
SECONDS = float(os.environ.get("PERF_SECONDS", "10"))
WARMUP = float(os.environ.get("PERF_WARMUP", "3"))
CASES = os.environ.get("PERF_CASES", "idle,behind,visible,bare,hidden").split(",")
ROUNDS = int(os.environ.get("PERF_ROUNDS", "2"))
OUT = os.environ.get("PERF_OUT", "target/perf")
CTRL_J = b"\n"
PALETTE = b"\x1b[112;6u"
PAPER = ("paper", "paper-hidden")
INTERACTIONS = (*PAPER, "todos-many", "todos-history")
FRAME_END = b"\x1b[?2026l"
TRACE = os.environ.get("PERF_TRACE") == "1"


class Terminal:
    """The binary on a PTY, answered as a terminal answers, its output counted."""

    def __init__(self, binary, args, env, cwd):
        self.pid, self.master = pty.fork()
        if self.pid == 0:
            os.chdir(cwd)
            os.execve(binary, [binary, *args], env)
        size = struct.pack("HHHH", ROWS, COLS, COLS * CW, ROWS * CH)
        fcntl.ioctl(self.master, termios.TIOCSWINSZ, size)
        self.text = env["CELLIX_SCREEN_TEXT"]
        self.tail = b""
        self.bytes = 0
        self.frames = 0
        self.last_frame = 0
        self.first_frame = 0
        self.frame_tail = b""
        self.alive = True
        self.changes = None
        # PERF_DUMP=dir keeps what the binary wrote in the measured window, split by action
        # (see perf_dump.py), to see what the bytes are.
        self.dump = None
        dump = os.environ.get("PERF_DUMP")
        self.dump_file = perf_dump.dump_file(dump, binary) if dump else None

    def answer(self, data):
        seen = self.tail + data
        replies = []
        if b"\x1b[16t" in seen:
            replies.append(f"\x1b[6;{CH};{CW}t")
        if b"\x1b[?1016$p" in seen:
            replies.append("\x1b[?1016;2$y")
        if b"\x1b]11;?" in seen:
            replies.append("\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\")
        for query in re.findall(rb"\x1b_Gi=(\d+),[^;\x1b]*a=q", seen):
            replies.append(f"\x1b_Gi={query.decode()};OK\x1b\\")
        if re.search(rb"\x1b\[c|\x1b\[0c", seen):
            replies.append("\x1b[?62;22c")
        self.tail = seen[-64:] if not replies else b""
        for reply in replies:
            os.write(self.master, reply.encode())

    def pump(self, seconds, until=None):
        deadline = time.monotonic() + seconds
        while self.alive:
            left = deadline - time.monotonic()
            if left <= 0:
                return
            wait = 0.001 if until else 0.05
            if until and self.changes is not None:
                events = self.changes.control(None, 2, min(left, wait))
                ready = any(event.ident == self.master for event in events)
            else:
                ready, _, _ = select.select([self.master], [], [], min(left, wait))
            if not ready:
                if until and until():
                    return
                continue
            try:
                data = os.read(self.master, 1 << 20)
            except OSError:
                data = b""
            if not data:
                self.alive = False
                return
            self.bytes += len(data)
            if self.dump:
                self.dump.write(data)
            seen = self.frame_tail + data
            ended = seen.count(FRAME_END)
            if ended:
                self.frames += ended
                self.last_frame = time.monotonic_ns()
                self.first_frame = self.first_frame or self.last_frame
            self.frame_tail = seen[-(len(FRAME_END) - 1):]
            # Questions come at the start and on focus; replies are only looked for while
            # what comes is small, which a frame of tiles isn't.
            if len(data) < 4096:
                self.answer(data)
            # Check for visible changes at a complete frame or a quiet PTY.
            # Parsing the screen on each chunk of a tile stalls the reader
            # while the program is still writing that frame.
            if ended and until and until():
                return

    def said(self):
        try:
            with open(self.text, encoding="utf8", errors="replace") as f:
                return f.read()
        except OSError:
            return ""

    def until(self, test, seconds=20):
        deadline = time.time() + seconds
        while time.time() < deadline and self.alive:
            if test(self.said()):
                self.pump(0.2)
                return True
            self.pump(0.05)
        return False

    def keys(self, data):
        os.write(self.master, data)
        self.pump(0.2)

    def command(self, words):
        self.keys(PALETTE)
        if not self.until(lambda text: "Type to search" in text):
            raise RuntimeError("the command palette did not open")
        self.keys(words.encode())
        if not self.until(lambda text: words in text):
            raise RuntimeError(f"no command named {words!r}")
        self.keys(b"\r")

    def painted(self):
        """What the pixel tiers painted, as (x, y, text): positions in cells, a run a line.
        A proportional page's letters aren't all in cells, so its words are found here."""
        try:
            lines = Path(self.text).with_suffix(".paint").read_text().splitlines()
        except OSError:
            return []
        runs = []
        for line in lines:
            parts = line.split("\t", 2)
            if len(parts) != 3:
                continue
            try:
                runs.append((float(parts[0]), float(parts[1]), parts[2]))
            except ValueError:
                continue
        return runs

    def painted_at(self, words, whole=False):
        """Where a run holding `words` starts: the place to click to put the caret in it.
        With `whole`, a run that is only those words, as a button's is."""
        for x, y, text in self.painted():
            if text.strip() == words if whole else words in text:
                return x + 0.2, round(y)
        if whole:
            return self.painted_at(words)
        raise RuntimeError(f"never painted {words!r}")

    def words(self):
        """The screen's text, and the words painted in pixels where there are pictures: a
        proportional page's letters don't all land in cells, so a check for its words needs
        the paint too."""
        return self.said() + "\n" + "\n".join(run for _, _, run in self.painted())

    def painted_text(self):
        """What the pixel tiers painted, without the positions: the page's own words only,
        where the writers in the side pane can't change it."""
        return [run for _, _, run in self.painted()]

    def locate(self, words, offset=0, minimum_x=0):
        for row, line in enumerate(self.said().splitlines()):
            col = line.find(words, minimum_x)
            if col >= 0:
                return col + offset, row
        raise RuntimeError(f"never found {words!r} on screen")

    def mouse(self, button, place, press=True):
        col, row = place
        try:
            centers = Path(self.text).with_suffix(".rows").read_text().split()
            y = int(centers[row])
        except (IndexError, OSError, ValueError):
            y = int((row + 0.5) * CH)
        # The two binaries can lay out the same PTY at different scales.
        # Use the width reported for this frame, just as for its row centres.
        try:
            width = int(Path(self.text).with_suffix(".cols").read_text())
        except (OSError, ValueError):
            width = CW
        x = int((col + 0.5) * width)
        return f"\x1b[<{button};{x + 1};{y + 1}{'M' if press else 'm'}".encode()

    def click(self, place, button=0):
        return self.mouse(button, place) + self.mouse(button, place, False)

    def response(self, event, check):
        # The screen files are replaced after the frame ends. On macOS
        # a 1 ms select timeout can take 10 ms. Wake on the directory
        # change too, so both versions are measured as soon as both the
        # completed frame and the requested words have arrived.
        if self.changes is None and hasattr(select, "kqueue"):
            self.directory = os.open(os.path.dirname(self.text), os.O_RDONLY)
            self.changes = select.kqueue()
            self.changes.control([
                select.kevent(self.master, filter=select.KQ_FILTER_READ, flags=select.KQ_EV_ADD),
                select.kevent(self.directory, filter=select.KQ_FILTER_VNODE,
                              flags=select.KQ_EV_ADD | select.KQ_EV_CLEAR, fflags=select.KQ_NOTE_WRITE),
            ], 0)
        if check(self.said()):
            raise RuntimeError("response already visible before input")
        began = time.monotonic_ns()
        os.write(self.master, event)
        found = False

        def visible():
            nonlocal found
            found = self.last_frame >= began and check(self.said())
            return found

        self.pump(3, until=visible)
        if not found:
            raise RuntimeError(f"input had no visible response: {event!r}\n{self.said()[:1500]}")
        return (time.monotonic_ns() - began) / 1e6

    def stop(self):
        try:
            try:
                os.kill(self.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                self.pump(0.05)
                done, _ = os.waitpid(self.pid, os.WNOHANG)
                if done:
                    return
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        finally:
            if self.changes is not None:
                self.changes.close()
                os.close(self.directory)
            os.close(self.master)


def cpu_seconds(pids):
    """CPU time used so far by each of `pids` that's still there."""
    if not pids:
        return {}
    out = subprocess.run(["ps", "-o", "pid=,time=", "-p", ",".join(map(str, pids))],
                         capture_output=True, text=True).stdout
    used = {}
    for line in out.splitlines():
        pid, clock = line.split()
        parts = [float(p) for p in clock.split(":")]
        seconds = 0.0
        for part in parts:
            seconds = seconds * 60 + part
        used[int(pid)] = seconds
    return used


def workspace_pids(project):
    """Include the detached server (older releases call it the broker).
    Its final argument is this run's unique, disposable project directory.
    On macOS /tmp and /private/tmp name the same place.
    """
    roots = {project, os.path.realpath(project)}
    paths = [f" {command} {root}" for command in ("serve", "workspace-broker") for root in roots]
    processes = subprocess.check_output(["ps", "-Aww", "-o", "pid=,command="], text=True,
                                        errors="replace")
    found = []
    for line in processes.splitlines():
        fields = line.strip().split(None, 1)
        if len(fields) == 2 and fields[1].endswith(tuple(paths)):
            found.append(int(fields[0]))
    return found


def hosts(cache):
    """The session hosts of a run, which hold its shells: their command names its cache."""
    out = subprocess.run(["pgrep", "-f", f"session-host {cache}"], capture_output=True, text=True).stdout
    return [int(p) for p in out.split()]


def counts(path, start, end):
    """The counters' lines written between two offsets of their file, summed."""
    totals = {}
    try:
        with open(path, "rb") as f:
            f.seek(start)
            chunk = f.read(end - start).decode("utf8", "replace")
    except OSError:
        return None
    # Whole lines only: the last may still be being written.
    lines = [line for line in chunk.split("\n")[:-1] if line.startswith("t=") and "present_ms=" in line]
    if not lines:
        return None
    for line in lines:
        for word in line.split():
            key, _, value = word.partition("=")
            if "/" in value or key == "t":
                continue
            totals[key] = totals.get(key, 0) + int(value)
    return totals


def percentile(values, fraction):
    ordered = sorted(values)
    return round(ordered[math.ceil(len(ordered) * fraction) - 1], 2) if ordered else None


def timing_ms(values):
    return {name: percentile(values, fraction) for name, fraction in
            (("p50", 0.5), ("p95", 0.95), ("p99", 0.99), ("worst", 1))}


def producer_command(label, rate, gate, style):
    return [sys.executable, "-I", PRODUCER, str(rate), gate, label, style]


def writer_samples(gate, writers, begin, end, style):
    result = {}
    written = {}
    for label, rate in writers:
        events = rows(f"{gate}.{label}")
        sample = [(seq, late, duration) for seq, wall, late, duration in events
                  if begin <= wall < end]
        written[label] = {seq for seq, _, _ in sample}
        deadlines = [seq for seq, wall, late, _ in events if begin <= wall - late < end]
        scheduled = deadlines[-1] - deadlines[0] + 1 if deadlines else 0
        # The inner PTY's output processing adds a carriage return before each newline.
        update_bytes = len(f"\rbench-output-00000000-{label}") + (style == "lines")
        result[label] = {
            "updates": len(sample), "expected": round(rate * (end - begin) / 1e9),
            "deadline_gaps": scheduled - len(deadlines),
            "bytes": len(sample) * update_bytes,
            "schedule_late_ms": timing_ms([(late - duration) / 1e6 for _, late, duration in sample]),
            "write_ms": timing_ms([duration / 1e6 for _, _, duration in sample]),
        }
    return result, written


def rows(path):
    try:
        return [tuple(map(int, row.split())) for row in Path(path).read_text().split("\n")[:-1]]
    except OSError:
        return []


def session_samples(cache, trace, written, begin, end):
    result = {}
    for log in Path(cache).rglob("*.log"):
        output = log.read_bytes()
        for label, sequences in written.items():
            marks = re.findall(rb"bench-output-(\d{8})-" + label.encode(), output)
            if not marks:
                continue
            session = {"pty_read_updates": len(sequences.intersection(map(int, marks)))}
            for stage in ("pty", "received", "consumed"):
                sample = [(size, waiting) for at, size, waiting in
                          rows(Path(trace) / f"{log.stem}.{stage}") if begin <= at < end]
                if sample:
                    session[stage] = {"bytes": sum(size for size, _ in sample), "reads": len(sample)}
                    if stage != "received":
                        unit = "bytes" if stage == "pty" else "chunks"
                        session[stage][f"queued_{unit}_sample_max"] = max(w for _, w in sample)
            result[label] = session
    return result


def bare_case(case, scratch):
    style = "lines" if case.endswith("-lines") else "rewrite"
    gate = os.path.join(scratch, f"bare-{time.monotonic_ns()}")
    writers = [(f"h{i+1}", 60) for i in range(4)]
    controls = []
    try:
        for label, rate in writers:
            pid, master = pty.fork()
            if pid == 0:
                for _, inherited in controls:
                    os.close(inherited)
                command = producer_command(label, rate, gate, style)
                os.execv(command[0], command)
            controls.append((pid, master))
        Path(gate).touch()
        began = time.monotonic_ns()
        begin = time.time_ns() + round(WARMUP * 1e9)
        end = begin + round(SECONDS * 1e9)
        deadline = began + round((WARMUP + SECONDS) * 1e9)
        output = {master: bytearray() for _, master in controls}
        while (left := deadline - time.monotonic_ns()) > 0:
            ready, _, _ = select.select(output, [], [], left / 1e9)
            for master in ready:
                found = os.read(master, 8192)
                if time.time_ns() >= begin:
                    output[master].extend(found)
        measured, written = writer_samples(gate, writers, begin, end, style)
        for (_, master), (label, _) in zip(controls, writers):
            measured[label]["pty_read_bytes"] = len(output[master])
            marks = re.findall(rb"bench-output-(\d{8})-" + label.encode(), output[master])
            measured[label]["pty_read_updates"] = len(written[label].intersection(map(int, marks)))
        return {"writers": measured}
    finally:
        for pid, master in controls:
            os.close(master)
            os.waitpid(pid, 0)


def add_todo(n):
    return {"kind": "add", "at": n, "id": f"bench{n:05}", "text": f"Review sample {n:05}",
            "owner": "Bench agent", "source": "bench"}


def write_events(path, events, mode="w"):
    with path.open(mode, encoding="utf8") as f:
        for event in events:
            f.write(json.dumps(event, separators=(",", ":")) + "\n")


def fixture(project, case):
    note = Path(project) / "notes.md"
    if case in PAPER:
        parts = ["# Effects of tidal mixing on eelgrass\n",
                 "We sampled each plot before restoration and again during spring tides. "
                 "The same observer recorded biomass and canopy cover at every visit.\n"]
        for n in range(22):
            parts += [f"## Evidence row {n:02d}\n",
                      "We excluded samples when the tidal logger was submerged for less than "
                      "two hours. Estimates use paired observations from the same transect.\n",
                      "Each plot was revisited after 30 days. The analysis retained the full "
                      "range of measurements and recorded the sampling conditions.\n"]
        note.write_text("\n".join(parts), encoding="utf8")
    else:
        note.write_text("# Notes\n\n" + "".join(f"Line {n} of a quiet file.\n" for n in range(60)))
    if case.startswith("todos-"):
        folder = Path(project) / ".cellix"
        folder.mkdir()
        log = folder / "todos.jsonl"
        write_events(log, (add_todo(n) for n in range(5_000 if case == "todos-many" else 8)))
        if case == "todos-history":
            write_events(log, ({"kind": "edit", "at": 100+n, "id": "bench00007",
                                "text": f"Recheck plot {n:05} after the spring tide"}
                               for n in range(50_000)), "a")
        return log
    return None


def interactions(term, case, log):
    samples = {}
    trials = int(os.environ.get("PERF_INPUT_TRIALS", "25"))

    def sample(name, event, check):
        if term.dump:
            term.dump.write(perf_dump.marker(name))
        samples.setdefault(name, []).append(term.response(event, check))

    if case in PAPER:
        passage = "We sampled each plot"
        if not term.until(lambda _text: passage in term.words()):
            raise RuntimeError(f"paper text did not appear; the screen says:\n{term.said()[:1500]}")
        # The page's words are painted, and each run says where its left is in cells, so a
        # click can put the caret in the paragraph. The row the harness reads from cells is
        # the wrong one for a proportional page: its click landed at the page's start.
        marker = "Evidence row 00"
        for _ in range(trials):
            # The click places the caret, and that frame settles before the sample: what the
            # typing check compares against is the page as it stands with the caret in it.
            term.keys(term.click(term.painted_at(passage)))
            before = term.painted_text()
            sample("typing", b"z", lambda _text: term.painted_text() != before)
            term.keys(b"\x7f")
            if not term.until(lambda _text: term.painted_text() == before):
                raise RuntimeError(f"backspace did not take the letter back:\n{term.words()[:1500]}")
            start = term.painted_at(passage)
            term.keys(term.click(start))
            end = (start[0] + 6.0, start[1])
            sample("selection", term.click(end, 4), lambda _text: "Ask (Alt" in term.said())
            term.keys(term.click(start))
            point = term.painted_at(marker)
            wheel = term.mouse(65, point) * 10
            sample("scroll", wheel, lambda _text: marker not in term.words() and "Evidence row" in term.words())
            term.keys(term.mouse(64, point) * 16)
            if not term.until(lambda _text: passage in term.words() and marker in term.words()):
                raise RuntimeError("scroll did not return to the first passage")
    else:
        term.command("Show To-dos")
        row = "Review sample 00000"
        if not term.until(lambda text: row in text):
            raise RuntimeError("to-do list did not appear")
        for n in range(trials):
            # An agent appends just as the author opens another item. The poll that sees
            # the new file may run at any point relative to the input and is sampled as such.
            write_events(log, [{"kind": "edit", "at": 100_000+n, "id": "bench00007",
                                "text": f"Agent updated plot {n}"}], "a")
            sample("open_todo", term.click(term.locate(row, 4)),
                   lambda text: "Description" in text and "Cancel" in text)
            term.keys(b"\x1b")
            if not term.until(lambda text: "Description" not in text):
                raise RuntimeError("to-do did not close")
    return {name: {"samples": values, **timing_ms(values)} for name, values in samples.items()}


def run_case(binary, case, scratch):
    home = tempfile.mkdtemp(prefix="home", dir=scratch)
    # Sessions need a host, whose socket needs a short path.
    cache = tempfile.mkdtemp(prefix="cx", dir="/tmp")
    project = tempfile.mkdtemp(prefix=f"project-{case}-", dir=scratch)
    todo_log = fixture(project, case)
    said_dir = tempfile.mkdtemp(prefix="said", dir=scratch)
    prof = os.path.join(scratch, f"prof-{case}-{os.getpid()}-{time.time_ns()}.log")
    gate = os.path.join(scratch, f"gate-{time.time_ns()}")
    trace = tempfile.mkdtemp(prefix="stages-", dir=scratch)
    env = {
        "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
        "HOME": home,
        "XDG_CACHE_HOME": cache,
        "TERM": "xterm-ghostty",
        "TERM_PROGRAM": "ghostty",
        "SHELL": "/bin/sh",
        "PS1": "$ ",
        "ENV": "",
        "LANG": "en_US.UTF-8",
        "CELLIX_MACHINE": "dev-box",
        "CELLIX_SCREEN_TEXT": os.path.join(said_dir, "screen.txt"),
        "CELLIX_PROF": prof,
    }
    if TRACE and case not in ("idle", "behind"):
        env["CELLIX_PTY_TRACE"] = trace
    launched = time.monotonic_ns()
    term = Terminal(binary, ["notes.md"], env, project)
    writers = []
    try:
        if not term.until(lambda text: "notes.md" in text):
            raise RuntimeError("never drew its first frame")
        style = "lines" if case.endswith("-lines") or case in INTERACTIONS else "rewrite"

        def command(label, rate):
            return (shlex.join(producer_command(label, rate, gate, style)) + "\r").encode()

        def answers(n):
            # The shell is there once it runs something: what it prints isn't what was typed.
            for _ in range(3):
                term.keys(f"printf 'ready%s\\n' {n}\r".encode())
                if term.until(lambda text: f"ready{n}" in text, 8):
                    return True
            return False

        if case == "behind":
            # The terminal says the window went behind another, as one does with focus events.
            term.keys(b"\x1b[O")
        if case == "visible":
            term.keys(CTRL_J)
            if not answers(1):
                raise RuntimeError("no shell in the side pane")
            term.keys(command("v1", 30))
            writers.append(("v1", 30))
        elif case.startswith("hidden") or case in INTERACTIONS:
            for index in range(5):
                if index == 0:
                    term.keys(CTRL_J)
                else:
                    term.command("New Terminal")
                    # The new tab is in front once what the last one was told is gone.
                    if not term.until(lambda text: "perf_producer" not in text):
                        raise RuntimeError("no new terminal tab")
                if not answers(index + 1):
                    raise RuntimeError("no shell in a new terminal")
                # The last tab, in front, stays at its prompt.
                if index < 4:
                    label = f"h{index + 1}"
                    term.keys(command(label, 60))
                    writers.append((label, 60))
            if case in INTERACTIONS and case != "paper-hidden":
                # From tab five Ctrl+J selects the first shell. This is the
                # original paper workload, with one writer visible.
                term.keys(CTRL_J)
        open(gate, "w").close()
        if case in ("visible", "paper") and not term.until(lambda text: "bench-output" in text):
            raise RuntimeError("the foreground writer printed nothing")
        # The screen's text is only for setting up: from here, writing it fails at once, and
        # costs both binaries the same.
        if case not in INTERACTIONS:
            os.chmod(said_dir, 0o500)
        term.pump(WARMUP)
        if case == "paper-hidden" and ("bench-output" in term.said() or "ready5" not in term.said()):
            raise RuntimeError("the quiet shell is not in front")
        workspace = workspace_pids(project)
        if not workspace:
            raise RuntimeError("no workspace server or broker for this folder")
        shells = hosts(cache)
        pids = [term.pid, *workspace, *shells]
        before = cpu_seconds(pids)
        mark = os.path.getsize(prof) if os.path.exists(prof) else 0
        bytes0, frames0 = term.bytes, term.frames
        term.dump = term.dump_file
        wall_start = time.time_ns()
        began = time.monotonic_ns()
        latency = None
        if case in INTERACTIONS:
            latency = interactions(term, case, todo_log)
        else:
            term.pump(SECONDS)
        ended = time.monotonic_ns()
        wall_end = time.time_ns()
        took = (ended - began) / 1e9
        after = cpu_seconds(pids)
        end = os.path.getsize(prof) if os.path.exists(prof) else 0
        main = (after.get(term.pid, 0) - before.get(term.pid, 0)) / took * 100
        if any(pid not in before or pid not in after for pid in [term.pid, *workspace]):
            raise RuntimeError("workspace or client exited during measurement")
        server = sum(after[p] - before[p] for p in workspace) / took * 100
        held = sum(after.get(p, 0) - before.get(p, 0) for p in shells) / took * 100
        if not term.first_frame:
            raise RuntimeError("no completed frame")
        result = {
            "cpu": round(main + server, 2),
            "client_cpu": round(main, 2),
            "server_cpu": round(server, 2),
            "startup_ms": round((term.first_frame - launched) / 1e6, 2),
            "hosts_cpu": round(held, 2),
            "bytes_per_s": round((term.bytes - bytes0) / took),
            "frames_per_s": round((term.frames - frames0) / took, 1),
        }
        if writers:
            result["writers"], written = writer_samples(gate, writers, wall_start, wall_end, style)
            stages = session_samples(cache, trace, written, wall_start, wall_end)
            for label, sample in result["writers"].items():
                sample.update(stages.get(label, {"pty_read_updates": 0}))
        if latency:
            result["input_latency_ms"] = latency
        kept = counts(prof, mark, end)
        if kept and kept.get("ms"):
            # Per second of what the lines cover, which is whole seconds inside the sample.
            seconds = kept.pop("ms") / 1000
            result["prof"] = {key: round(value / seconds, 1) for key, value in kept.items()}
        return result
    finally:
        try:
            os.chmod(said_dir, 0o700)
        except OSError:
            pass
        term.stop()
        # Sessions outlive Cellix: their hosts go, and the writers with them.
        leftovers.end_hosts(cache)
        subprocess.run(["pkill", "-9", "-f", gate])
        shutil.rmtree(cache, ignore_errors=True)


def evidence_failures(found, expect_trace):
    for writer, data in found.get("writers", {}).items():
        if data["updates"] < data["expected"] * 0.7:
            yield f"{writer} wrote {data['updates']} of {data['expected']} expected updates"
        if data["pty_read_updates"] < data["expected"] * 0.7:
            yield f"PTY read {data['pty_read_updates']} of {data['expected']} updates from {writer}"
        if expect_trace:
            for stage in ("pty", "received", "consumed"):
                if stage not in data:
                    yield f"{stage} did not record output from {writer}"
                elif data[stage]["bytes"] < data["bytes"] * 0.7:
                    yield f"{stage} measured {data[stage]['bytes']} of {data['bytes']} bytes from {writer}"
    for action, data in found.get("input_latency_ms", {}).items():
        if data["p95"] > 50:
            yield f"{action} p95 was {data['p95']} ms (target 50 ms)"


def main():
    # Stopped by the guard for its time, the run still ends its server and hosts (#166).
    leftovers.stop_on_term()
    candidate = os.path.abspath(sys.argv[1])
    baseline = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2] else None
    variants = {"candidate": candidate, **({"baseline": baseline} if baseline else {})}
    scratch = tempfile.mkdtemp(prefix="cellix-perf-")
    controls = [case for case in CASES if case.startswith("bare")]
    workloads = [case for case in CASES if case not in controls]
    results = {name: {case: [] for case in workloads} for name in variants}
    bare = {case: [] for case in controls}
    failed = []
    try:
        for round_ in range(1, ROUNDS + 1):
            order = list(variants)
            if round_ % 2 == 0:
                order.reverse()
            for case in CASES:
                is_bare = case in controls
                for name in ["control"] if is_bare else order:
                    tag = f"{name} {case} round {round_}"
                    try:
                        if is_bare:
                            found = bare_case(case, scratch)
                            bare[case].append(found)
                        else:
                            found = run_case(variants[name], case, scratch)
                            results[name][case].append(found)
                    except RuntimeError as e:
                        failed.append(f"{tag}: {e}")
                        print(f"FAILED {tag}: {e}", flush=True)
                    else:
                        failed.extend(f"{tag}: {e}" for e in evidence_failures(
                            found, TRACE and name == "candidate"))
                        print(f"{tag}: {json.dumps(found)}", flush=True)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)

    def mean(runs, key, inside=None):
        values = [(run.get(inside) or {}).get(key) if inside else run.get(key) for run in runs]
        values = [v for v in values if v is not None]
        return round(sum(values) / len(values), 2) if values else None

    print(f"\nperf: {SECONDS:.0f} s samples after {WARMUP:.0f} s warm-up, {ROUNDS} rounds, {COLS}x{ROWS}")
    head = f"{'case':<8} {'binary':<10} {'cpu %':>7} {'hosts %':>8} {'bytes/s':>9} {'frames/s':>9}"
    head += f" {'start ms':>9} {'wakes/s':>8} {'draws/s':>8} {'sent/s':>7} {'tiles/s':>8} {'rows/s':>7}"
    print(head)
    summary = {}
    for case in workloads:
        for name in variants:
            runs = results[name][case]
            metrics = ("cpu", "client_cpu", "server_cpu", "startup_ms", "hosts_cpu",
                       "bytes_per_s", "frames_per_s")
            row = {key: mean(runs, key) for key in metrics}
            for key in ("wakes", "draws", "sent", "tiles", "rows", "input", "output", "tick", "poll",
                        "resize", "scroll", "hidden", "presents"):
                row[key] = mean(runs, key, "prof")
            summary.setdefault(case, {})[name] = row
            show = lambda v: "-" if v is None else f"{v:g}"
            print(f"{case:<8} {name:<10} {show(row['cpu']):>7} {show(row['hosts_cpu']):>8} "
                  f"{show(row['bytes_per_s']):>9} {show(row['frames_per_s']):>9} "
                  f"{show(row['startup_ms']):>9} {show(row['wakes']):>8} "
                  f"{show(row['draws']):>8} {show(row['sent']):>7} {show(row['tiles']):>8} {show(row['rows']):>7}")
    os.makedirs(OUT, exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    if baseline:
        for case in workloads:
            if case in INTERACTIONS:
                continue
            before, after = summary[case]["baseline"]["cpu"], summary[case]["candidate"]["cpu"]
            if before is not None and after is not None and after > before * 1.25 and after - before > 0.5:
                failed.append(f"{case}: the candidate takes {after}% CPU where the baseline took {before}%")
    path = os.path.join(OUT, f"perf-{stamp}.json")
    with open(path, "w") as f:
        hashes = {}
        for name, binary in variants.items():
            with open(binary, "rb") as executable:
                # Apple's bundled Python predates hashlib.file_digest.
                digest = hashlib.sha256()
                for block in iter(lambda: executable.read(1024 * 1024), b""):
                    digest.update(block)
                hashes[name] = digest.hexdigest()
        source = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
        json.dump({"variants": variants, "sha256": hashes, "source_head": source,
                   "machine": platform.platform(), "geometry": [COLS, ROWS, CW, CH],
                   "transport": "local headless PTY", "seconds": SECONDS, "warmup": WARMUP,
                   "pty_trace": TRACE, "bare": bare, "runs": results, "summary": summary,
                   "failures": failed}, f, indent=1)
    print(f"Report saved to {path}")
    if failed:
        print("\n" + "\n".join(failed))
        sys.exit(1)


if __name__ == "__main__":
    main()
