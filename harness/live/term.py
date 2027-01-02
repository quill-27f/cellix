#!/usr/bin/env python3
"""A headless terminal for the real binary: it answers Cellix's questions, keeps the Kitty
graphics a terminal would keep, and writes what's on screen as a PNG. No window, no focus,
and unlike `harness/x snapshot` it goes through the tile cache and smooth scrolling, so it
sees what a person sees.

    term.py <script.json> <command...>

The script is a list of steps:
    ["wait", seconds]            ["keys", "text, with \\e as ESC"]
    ["click", col, row]          ["right", col, row]       ["middle", col, row]
    ["ctrl", col, row]           A click with Ctrl held.
    ["shift", col, row]          A click with Shift held. As in Ghostty, it reaches Cellix only
                                 once Cellix has asked for Shift with XTSHIFTESCAPE; until then
                                 the terminal keeps it, and nothing is sent.
    ["double", col, row]         ["triple", col, row]      ["drag", col, row, col, row]
    ["press", col, row]          ["hold", col, row]        A press, and a move with it still held.
    ["release", col, row]        Lets go of what a press holds.
    ["move", col, row]           ["wheel", col, row, notches]  (negative is up)
    ["tip", col, row, notches]   The wheel tipped sideways: to the right, or left when negative.
    ["paste", "text"]            ["resize", cols, rows]
    ["shot", "out.png"]          ["log", "label"]
    ["exit"]                     Waits for the program to quit of its own accord.
    ["sync", "stage"]            Keeps drawing until the other terminal reaches the same stage.
    ["until", "text"]            Waits until the screen says it, and fails the script if it never does.
    ["gone", "text"]             Waits until the screen no longer says it.
    ["gone-painted", "text"]     Likewise for a proportional label in pixels.
    ["until-painted", "text"]    Waits until a proportional label says it, as a tooltip does,
                                 which the screen's text doesn't have.
    ["until", "text", seconds]   Either, giving up after that long rather than 20 seconds.
    ["settled", "what", seconds] Waits until Cellix no longer says it's still to come in for the
                                 screen, as "spelling" for a page's marks, which come a moment
                                 after the page.
    ["timed", "label", <step>]   Runs a step, and logs how long until the screen answered.
    ["bytes", "label"]           Logs the bytes written to the terminal since the last of these,
                                 and how many of the pictures came as files, and their bytes.

A place can be named by what the screen says there rather than by column and row, so a step
still finds it when the layout moves: ["click", ["Words"]] in place of ["click", col, row].
The list is [words, columns right, rows down, which]: the place is that far from the first
letter of the words, one column right and no rows down unless said, on the first row that
says them, or with which as -1 the last place that does, the last of them on the last row
that says them. It waits for the words as "until" does. Rows down
can be a fraction, for a control drawn lifted off the row its words are counted on.

Settings come from the environment: TERM_SIZE=170x46, TERM_CELL=17x36, TERM_PADDING=10x8,
TERM_BG=101114 (herdr's frame, which the dark theme stands on). As Ghostty does, it takes a picture as a temporary file (`t=t`) from /tmp,
/dev/shm or its own TMPDIR, reads it and deletes it; TERM_FILES=0 makes it a terminal that
doesn't. TERM_ROW is the height in pixels of a row of Cellix's own, where its rows are
taller than a line: TERM_SIZE and every step's row are then in those rows, and this terminal
has as many lines as hold them. Clipboard writes and timings are printed. Stop when the script ends.

The terminal is sent pictures, so it can't read the screen. With CELLIX_SCREEN_TEXT set to a
path, Cellix writes the screen's text there on every frame: "until" reads it, and each shot
leaves that text beside its PNG. Beside it, with ".rows" for its ending, Cellix says how far
down the middle of each row is, and a press on a row goes there; with ".cols", how wide a
column is where its columns aren't the terminal's, under another Interface size. A script whose "until" never comes takes no more shots and
exits with 3, so a picture of the wrong surface is never written."""
import subprocess, base64, fcntl, json, os, pty, re, select, signal, struct, sys, termios, time, zlib


def pair(name, default):
    a, b = os.environ.get(name, default).split("x")
    return int(a), int(b)


COLS, ROWS = pair("TERM_SIZE", "170x46")
CW, CH = pair("TERM_CELL", "17x36")
PAD_X, PAD_Y = pair("TERM_PADDING", "10x8")
ROW = int(os.environ.get("TERM_ROW", CH))
COLUMN = int(os.environ.get("TERM_COLUMN", CW))

def columns(cols):
    """Physical terminal columns for a script in Cellix's default columns."""
    return -(-cols * COLUMN // CW)

COLS = columns(COLS)


def lines(rows):
    """The terminal's lines that hold so many of Cellix's rows."""
    return -(-rows * ROW // CH)
BG = bytes.fromhex(os.environ.get("TERM_BG", "101114"))
TEXT = os.environ.get("CELLIX_SCREEN_TEXT")


def said():
    """What Cellix says is on screen, as text. Empty before its first frame."""
    try:
        with open(TEXT, encoding="utf8", errors="replace") as f:
            return f.read()
    except (OSError, TypeError):
        return ""


def painted_text():
    """The actual text of proportional labels, with their positions."""
    try:
        with open(os.path.splitext(TEXT)[0] + ".paint", encoding="utf8") as f:
            return f.read()
    except (OSError, TypeError):
        return None


def settling():
    """What Cellix says is still to come in for the screen, a word a line, or None before it
    has said."""
    try:
        with open(os.path.splitext(TEXT)[0] + ".settling", encoding="utf8") as f:
            return f.read().split("\n")
    except (OSError, TypeError):
        return None
CHANNEL = lambda byte: f"{byte:02x}{byte:02x}"
BACKGROUND = "/".join(CHANNEL(b) for b in BG)


class Screen:
    """The part of a terminal Cellix's pixel tiers use."""

    def __init__(self):
        self.images = {}  # id -> (width, height, rgb)
        self.partial = {}
        self.placements = {}  # (id, number) -> placement
        self.order = 0
        self.row, self.col = 0, 0
        self.pending = None  # the control of a chunked transmit
        self.clipboard = []
        self.replies = []
        self.buffer = b""
        self.frames = 0
        self.pixel_mouse = False
        self.shift = False  # whether Shift with the mouse goes to the program (XTSHIFTESCAPE)
        self.files = 0  # pictures taken from files, and their bytes
        self.filed = 0

    def mouse(self, button, col, row, press=True):
        if self.pixel_mouse:
            x, y = across(col) + 1, middle(row) + 1
        else:
            x, y = int(col) + 1, int(row) + 1
        return f"\x1b[<{button};{x};{y}{'M' if press else 'm'}".encode()

    def feed(self, data):
        self.buffer += data
        while self.buffer:
            start = self.buffer.find(b"\x1b")
            if start < 0:
                self.buffer = b""
                return
            self.buffer = self.buffer[start:]
            used = self.escape(self.buffer)
            if used == 0:
                return  # incomplete, wait for more
            self.buffer = self.buffer[used:]

    def escape(self, b):
        if len(b) < 2:
            return 0
        kind = b[1:2]
        if kind == b"_":
            end = b.find(b"\x1b\\")
            if end < 0:
                return 0
            self.graphics(b[3:end])
            return end + 2
        if kind == b"]":
            end = min((i for i in (b.find(b"\x07"), b.find(b"\x1b\\")) if i >= 0), default=-1)
            if end < 0:
                return 0
            self.osc(b[2:end])
            return end + (1 if b[end:end + 1] == b"\x07" else 2)
        if kind == b"[":
            match = re.match(rb"\x1b\[([?<>=]?)([0-9;:]*)([$ ]?)([@-~])", b)
            if not match:
                return 0 if len(b) < 64 else 2
            self.csi(*match.groups())
            return match.end()
        return 2

    def csi(self, private, args, middle, final):
        if final == b"H":
            parts = [int(p or 1) for p in args.split(b";")] if args else [1, 1]
            self.row, self.col = parts[0] - 1, (parts[1] if len(parts) > 1 else 1) - 1
        elif final == b"t" and args == b"16":
            self.replies.append(f"\x1b[6;{CH};{CW}t")
        elif final == b"c" and not private:
            self.replies.append("\x1b[?62;22c")
        elif final == b"p" and middle == b"$" and args == b"1016":
            self.replies.append(f"\x1b[?1016;{1 if self.pixel_mouse else 2}$y")
        elif private == b"?" and b"1016" in args.split(b";") and final in (b"h", b"l"):
            self.pixel_mouse = final == b"h"
        elif final == b"l" and args == b"2026":
            self.frames += 1
        elif final == b"s" and private == b">":
            self.shift = args == b"1"
        elif final == b"J" and args == b"2":
            pass

    def osc(self, body):
        if body == b"11;?":
            self.replies.append(f"\x1b]11;rgb:{BACKGROUND}\x1b\\")
        elif body.startswith(b"52;c;"):
            text = base64.b64decode(body[5:]).decode("utf8", "replace")
            self.clipboard.append(text)
            print(f"clipboard: {text!r}", flush=True)

    def graphics(self, body):
        control, _, payload = body.partition(b";")
        keys = dict(p.split("=", 1) for p in control.decode().split(",") if "=" in p)
        action = keys.get("a", "t")
        if self.pending is not None and "a" not in keys:
            keys, action = {**self.pending, "m": keys.get("m", "0")}, "t"
        if action == "q":
            taken = keys.get("t", "d") != "t" or self.take(payload) is not None
            self.replies.append(f"\x1b_Gi={keys['i']};{'OK' if taken else 'EINVAL:refused'}\x1b\\")
        elif action == "t" and keys.get("t") == "t":
            data = self.take(payload)
            if data is not None:
                data = zlib.decompress(data) if keys.get("o") == "z" else data
                self.images[int(keys["i"])] = (int(keys["s"]), int(keys["v"]), data)
        elif action == "t":
            image = int(keys["i"])
            self.partial[image] = self.partial.get(image, b"") + payload
            if keys.get("m") == "1":
                self.pending = keys
                return
            self.pending = None
            data = zlib.decompress(base64.b64decode(self.partial.pop(image)))
            self.images[image] = (int(keys["s"]), int(keys["v"]), data)
        elif action == "p":
            self.order += 1
            image, number = int(keys["i"]), int(keys.get("p", 0))
            get = lambda k: int(keys.get(k, 0))
            self.placements[(image, number)] = dict(
                order=self.order, row=self.row, col=self.col, z=get("z"), y_off=get("Y"), x_off=get("X"),
                sx=get("x"), sy=get("y"), sw=get("w"), sh=get("h"),
            )
        elif action == "d":
            what = keys.get("d", "a")
            if what == "A":
                self.images.clear()
                self.placements.clear()
            elif what == "I":
                self.images.pop(int(keys["i"]), None)
                self.drop(lambda k, p: k[0] == int(keys["i"]))
            elif what == "i":
                image, number = int(keys["i"]), int(keys.get("p", 0))
                self.drop(lambda k, p: k[0] == image and (not number or k[1] == number))
            elif what == "z":
                self.drop(lambda k, p: p["z"] == int(keys["z"]))

    def take(self, payload):
        """A temporary file's bytes, read and the file deleted, as Ghostty does: only from a
        temp folder, and only with tty-graphics-protocol in its name. None where it's refused,
        and then the file is left."""
        if os.environ.get("TERM_FILES") == "0":
            return None
        path = base64.b64decode(payload).decode()
        real = os.path.realpath(path)
        own = os.environ.get("TMPDIR", "/tmp").rstrip("/") or "/"
        temp = ["/tmp", "/private/tmp", "/dev/shm", own, os.path.realpath(own)]
        inside = any(real == d or real.startswith(d.rstrip("/") + "/") for d in temp)
        if not inside or "tty-graphics-protocol" not in real or not os.path.isfile(real):
            return None
        with open(real, "rb") as f:
            data = f.read()
        os.unlink(real)
        self.files += 1
        self.filed += len(data)
        return data

    def drop(self, test):
        for key in [k for k, p in self.placements.items() if test(k, p)]:
            del self.placements[key]

    def picture(self):
        # The whole window: Ghostty lets an image run over its right and bottom padding.
        width, height = COLS * CW + PAD_X * 2, lines(ROWS) * CH + PAD_Y * 2
        canvas = bytearray(BG * (width * height))
        for (image, _), p in sorted(self.placements.items(), key=lambda i: (i[1]["z"], i[1]["order"])):
            if image not in self.images:
                continue
            iw, ih, rgb = self.images[image]
            sw, sh = p["sw"] or iw, p["sh"] or ih
            left, top = PAD_X + p["col"] * CW + p["x_off"], PAD_Y + p["row"] * CH + p["y_off"]
            for line in range(sh):
                y = top + line
                if not 0 <= y < height:
                    continue
                source = ((p["sy"] + line) * iw + p["sx"]) * 3
                run = min(sw, width - left)
                canvas[(y * width + left) * 3:(y * width + left + run) * 3] = rgb[source:source + run * 3]
        return width, height, bytes(canvas)


def png(path, width, height, rgb):
    rows = [rgb[y * width * 3:(y + 1) * width * 3] for y in range(height)]
    raw = b"".join(b"\0" + r for r in rows)

    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header))
        f.write(chunk(b"IDAT", zlib.compress(raw, 3)) + chunk(b"IEND", b""))


def middle(row):
    """How far down the window the middle of a row is, in pixels. The rows at Cellix's foot
    stand below where they begin, and it says where each row is beside the screen's text.
    A fraction of a row goes that far on from the whole row's middle."""
    whole = int(row // 1)
    past = int((row - whole) * ROW)
    try:
        with open(os.path.splitext(TEXT)[0] + ".rows", encoding="utf8") as f:
            middles = [int(n) for n in f.read().split()]
        if 0 <= whole < len(middles):
            return middles[whole] + past
    except (OSError, TypeError, ValueError):
        pass
    return int((whole + 0.5) * ROW) + past


def column_width():
    """How wide a column is, in pixels. Under Cellix's Interface size its columns are its own,
    and it says how wide one is beside the screen's text."""
    try:
        with open(os.path.splitext(TEXT)[0] + ".cols", encoding="utf8") as f:
            return int(f.read().strip())
    except (OSError, TypeError, ValueError):
        # No sidecar means the physical terminal column. This happens at
        # 90% when the 110% base rounds back to the terminal's own cell.
        return CW if TEXT else COLUMN


def across(col):
    """How far across the window the middle of a column is, in pixels."""
    return int((col + 0.5) * column_width())


def close_inherited():
    """Closes what whatever started this left open, so neither this nor the program holds it.
    A test that opens a terminal of its own with forkpty leaves it open to anything started
    meanwhile, and a copy held here kept that terminal open after its test closed it: the
    program in it never heard it go."""
    for name in os.listdir("/dev/fd"):
        if int(name) > 2:
            try:
                os.close(int(name))
            except OSError:
                pass


def main():
    close_inherited()
    script = json.load(open(sys.argv[1]))
    pid, master = pty.fork()
    if pid == 0:
        os.environ["TERM"] = "xterm-ghostty"
        os.environ["TERM_PROGRAM"] = "ghostty"
        os.execvp(sys.argv[2], sys.argv[2:])

    def set_size(cols, rows):
        size = struct.pack("HHHH", lines(rows), cols, cols * CW, lines(rows) * CH)
        fcntl.ioctl(master, termios.TIOCSWINSZ, size)

    set_size(COLS, ROWS)
    screen = Screen()
    # Pixel scenes consume Kitty messages. A plain console receives ANSI
    # instead. Replay that stream with its actual attributes and cursor.
    console = os.environ.get("CELLIX_TOUR_CONSOLE") if os.environ.get("CELLIX_TIER") == "cells" else None
    stream = bytearray()
    cols, screen_rows = COLS, ROWS
    mouse = screen.mouse
    alive = [True]
    received = [0]
    missed = []
    counted = [0, 0, 0]  # bytes, files and their bytes at the last "bytes" step

    def pump(seconds):
        """Runs the terminal for a while. Returns seconds until the first frame, if any."""
        deadline = time.time() + seconds
        started, first = time.time(), None
        frames = screen.frames
        while True:
            left = deadline - time.time()
            if left <= 0:
                return first
            ready, _, _ = select.select([master], [], [], min(left, 0.02))
            if master in ready:
                try:
                    data = os.read(master, 1 << 20)
                except OSError:
                    data = b""
                if not data:
                    alive[0] = False
                    return first
                if b"panicked" in data:
                    text = re.sub(rb"\x1b[\[_\]][^\x1b]*(\x1b\\\\)?", b"", data)
                    print(text.decode("utf8", "replace")[-600:], flush=True)
                received[0] += len(data)
                if console:
                    stream.extend(data)
                screen.feed(data)
            for reply in screen.replies:
                os.write(master, reply.encode())
            screen.replies.clear()
            if first is None and screen.frames != frames and has_content(screen):
                first = time.time() - started

    def has_content(_):
        return True

    def find(words, right=1, down=0, which=0, painted=False):
        """The column and row of a place named by what the screen says there."""
        deadline = time.time() + 20
        while alive[0]:
            hits = []
            if painted:
                # A page may fit several letters in a cell. In this case
                # measure the offset from the painted run's left edge.
                for line in (painted_text() or "").splitlines():
                    fields = line.split("\t", 2)
                    if len(fields) == 3 and words in fields[2]:
                        hits.append((float(fields[0]), round(float(fields[1]))))
            else:
                for y, line in enumerate(said().split("\n")):
                    at = line.find(words)
                    while at >= 0:
                        hits.append((at, y))
                        at = line.find(words, at + 1)
            if hits:
                col, row = hits[which]
                # Fine clicks reach into a painted button. A console has
                # only the row containing its label, including its top edge.
                if console:
                    down = int((down + 0.5) // 1)
                return [col + right, row + down]
            if time.time() > deadline or not TEXT:
                missed.append("never showed " + repr(words))
                return None
            pump(0.05)
        return None

    def placed(step):
        """A step with each place named by words turned into its column and row."""
        if step[0] == "timed":
            return step
        out = [step[0]]
        for part in step[1:]:
            if isinstance(part, list):
                at = find(*part)
                if at is None:
                    return None
                out += at
            else:
                out.append(part)
        return out

    def run(step):
        nonlocal cols, screen_rows
        step = placed(step)
        if step is None:
            return
        kind = step[0]
        if kind == "wait":
            pump(step[1])
        elif kind == "exit":
            deadline = time.time() + 20
            while alive[0] and time.time() < deadline:
                pump(0.05)
            if alive[0]:
                missed.append("the program never exited")
        elif kind == "sync":
            # Both terminals must keep taking frames while their partner catches up.
            with open(f"{TEXT}.{step[1]}", "w"):
                pass
            deadline = time.time() + 20
            while not os.path.exists(f"{os.environ['TERM_PEER']}.{step[1]}"):
                if not alive[0] or time.time() >= deadline:
                    missed.append("other terminal missed " + step[1])
                    return
                pump(0.05)
        elif kind == "until-file":
            # A hidden program can report a resize before the window redraws.
            deadline = time.monotonic() + 10
            while alive[0]:
                try:
                    with open(step[1], encoding="utf-8") as f:
                        contents = f.read()
                except FileNotFoundError:
                    contents = ""
                if step[2] in contents:
                    break
                if time.monotonic() >= deadline:
                    missed.append(f"{step[1]} missing {step[2]!r} in {contents!r}")
                    return
                pump(0.05)
        elif kind in ("until", "gone"):
            deadline = time.time() + (step[2] if len(step) > 2 else 20)
            # A page's words are painted by their own widths, and not all their letters land in
            # the cells the screen's text is read from.
            def there():
                return step[1] in said() or (kind == "until" and step[1] in (painted_text() or ""))

            while there() == (kind == "gone") and alive[0]:
                if time.time() > deadline or not TEXT:
                    missed.append(("never showed " if kind == "until" else "still showed ") + repr(step[1]))
                    return
                pump(0.05)
            # The frame that says it is on its way to the terminal as well.
            pump(0.1)
        elif kind in ("settled", "gone-painted", "until-painted"):
            deadline = time.time() + (step[2] if len(step) > 2 else 20)
            while alive[0]:
                still = settling() if kind == "settled" else painted_text()
                if still is not None and (step[1] in still) == (kind == "until-painted"):
                    break
                if time.time() > deadline or not TEXT:
                    said_so = "never painted " if kind == "until-painted" else "never settled "
                    missed.append(said_so + repr(step[1]))
                    return
                pump(0.05)
            # The frame with what came in is on its way to the terminal as well.
            pump(0.3)
        elif kind == "keys":
            os.write(master, step[1].replace("\\e", "\x1b").encode())
            pump(0.25)
        elif kind == "paste":
            os.write(master, f"\x1b[200~{step[1]}\x1b[201~".encode())
            pump(0.25)
        elif kind in ("click", "right", "middle", "ctrl"):
            button = {"click": 0, "middle": 1, "right": 2, "ctrl": 16}[kind]
            os.write(master, mouse(button, step[1], step[2]))
            pump(0.02)
            os.write(master, mouse(button, step[1], step[2], False))
            pump(0.25)
        elif kind == "shift":
            if screen.shift:
                os.write(master, mouse(4, step[1], step[2]))
                pump(0.02)
                os.write(master, mouse(4, step[1], step[2], False))
            else:
                print("shift click kept by the terminal: Cellix never asked for it", flush=True)
            pump(0.25)
        elif kind in ("double", "triple"):
            # The presses go together, as a terminal holds them for a program still drawing the
            # frame the first one asked for. Sent apart, a slow frame under load took the second
            # past a double click's time, and the scene had a caret where a word should be.
            presses = b"".join(mouse(0, step[1], step[2], down)
                               for _ in range(2 if kind == "double" else 3) for down in (True, False))
            os.write(master, presses)
            pump(0.3)
        elif kind == "drag":
            os.write(master, mouse(0, step[1], step[2]))
            pump(0.03)
            os.write(master, mouse(32, step[3], step[4]))
            pump(0.03)
            os.write(master, mouse(0, step[3], step[4], False))
            pump(0.25)
        elif kind == "press":
            os.write(master, mouse(0, step[1], step[2]))
            pump(0.1)
        elif kind == "hold":
            os.write(master, mouse(32, step[1], step[2]))
            pump(0.25)
        elif kind == "release":
            os.write(master, mouse(0, step[1], step[2], False))
            pump(0.25)
        elif kind == "move":
            os.write(master, mouse(35, step[1], step[2]))
            pump(0.2)
        elif kind == "wheel":
            button = 65 if step[3] > 0 else 64
            for _ in range(abs(step[3])):
                os.write(master, mouse(button, step[1], step[2]))
                pump(0.09)
            pump(0.25)
        elif kind == "tip":
            button = 67 if step[3] > 0 else 66
            for _ in range(abs(step[3])):
                os.write(master, mouse(button, step[1], step[2]))
                pump(0.09)
            pump(0.25)
        elif kind == "resize":
            # Until Cellix has drawn a frame at the new size, then a while longer. Under load
            # it took more than the 0.4 s pumped, and an "until" for words already on the
            # screen passed on the old frame: a shot then had the old size, and "bytes" none.
            frames = screen.frames
            cols, screen_rows = columns(step[1]), step[2]
            # CellBackend invalidates the screen on resize.
            stream.clear()
            set_size(cols, screen_rows)
            sent = time.time()
            while screen.frames == frames and time.time() - sent < 10 and alive[0]:
                pump(0.02)
            pump(0.4)
        elif kind == "shot":
            # A frame is prepared whole and then written, so a slow build looks quiet
            # while it's still drawing. Half a change is nobody's screen.
            quiet = time.time()
            start = time.time()
            while time.time() - quiet < 1.2 and time.time() - start < 10 and alive[0]:
                before = received[0] + screen.filed
                pump(0.02)
                if received[0] + screen.filed - before > 256:
                    quiet = time.time()
            if console:
                w, h = cols * CW, screen_rows * CH
                rendered = subprocess.run([console, *map(str, (cols, screen_rows, CW, CH, *BG))],
                                          input=stream, capture_output=True, check=True)
                if len(rendered.stdout) != w * h * 3:
                    raise RuntimeError("incomplete cell picture")
                # Keep the same margins and geometry as a pixel scene.
                margin = BG * PAD_X
                ends = BG * ((w + PAD_X * 2) * PAD_Y)
                lines_rgb = [margin + rendered.stdout[i:i+w*3] + margin
                             for i in range(0, len(rendered.stdout), w*3)]
                png(step[1], w + 2 * PAD_X, h + 2 * PAD_Y, ends + b"".join(lines_rgb) + ends)
                with open(os.path.splitext(step[1])[0] + ".glyphs", "wb") as missing:
                    missing.write(rendered.stderr)
            else:
                png(step[1], *screen.picture())
            if TEXT:
                with open(os.path.splitext(step[1])[0] + ".txt", "w", encoding="utf8") as f:
                    f.write(said())
                # Where the text's rows and columns stand in the picture, so a check of the
                # picture (harness/air) can name the words a finding is on.
                rows = []
                try:
                    with open(os.path.splitext(TEXT)[0] + ".rows", encoding="utf8") as f:
                        rows = [int(n) for n in f.read().split()]
                except (OSError, ValueError):
                    pass
                with open(os.path.splitext(step[1])[0] + ".geom", "w", encoding="utf8") as f:
                    json.dump({"pad_x": PAD_X, "pad_y": PAD_Y, "column": column_width(),
                               "row": ROW, "middles": rows}, f)
        elif kind == "log":
            print(step[1], flush=True)
        elif kind == "bytes":
            now = [received[0], screen.files, screen.filed]
            wire, files, filed = (a - b for a, b in zip(now, counted))
            counted[:] = now
            print(f"{step[1]}: {wire} bytes written, {files} files of {filed} bytes", flush=True)
        elif kind == "bg":
            # The terminal turns light or dark, as a Mac does at sunset, and the window comes
            # back into focus.
            global BACKGROUND
            os.write(master, b"\x1b[O")
            pump(0.3)
            BACKGROUND = "/".join(CHANNEL(b) for b in bytes.fromhex(step[1]))
            os.write(master, b"\x1b[I")
            pump(0.5)
        elif kind == "run":
            # A command beside the program, as an agent's hook or a restart would come.
            subprocess.run(step[1], shell=True, input=step[2] if len(step) > 2 else None,
                           text=True, capture_output=True, timeout=20)
            pump(0.4)
        elif kind == "timed":
            sent = time.time()
            frames = screen.frames
            inner = step[2]
            if inner[0] == "keys":
                os.write(master, inner[1].replace("\\e", "\x1b").encode())
            else:
                button = {"click": 0, "right": 2}[inner[0]]
                os.write(master, mouse(button, inner[1], inner[2]))
                os.write(master, mouse(button, inner[1], inner[2], False))
            while screen.frames == frames and time.time() - sent < 5 and alive[0]:
                pump(0.002)
            print(f"{step[1]}: {(time.time() - sent) * 1000:.0f} ms", flush=True)
            pump(0.2)

    # A cold start can take seconds, so wait for a real frame rather than guessing.
    deadline = time.time() + 20
    # CellBackend finishes an ANSI synchronized update without any Kitty placements.
    while not (screen.frames if console else screen.placements) and alive[0] and time.time() < deadline:
        pump(0.05)
    pump(0.4)
    # And with the screen told as text, until it has said its first frame.
    while TEXT and not said().strip() and alive[0] and time.time() < deadline:
        pump(0.05)
    # Where Cellix traces its input and frames (CELLIX_INPUT_TRACE), the steps go too, so the
    # trace says which step each of its lines answers. They're the test's own script, so what
    # they type is said; what Cellix writes never says what was typed. The file is opened as
    # Cellix opens it: private, and never through a link.
    trace_path = os.environ.get("CELLIX_INPUT_TRACE")

    def trace(what):
        if not trace_path:
            return
        try:
            fd = os.open(trace_path, os.O_WRONLY | os.O_APPEND | os.O_CREAT | os.O_NOFOLLOW, 0o600)
        except OSError:
            return
        with os.fdopen(fd, "a") as f:
            now = time.time()
            f.write(f"{int(now)}.{int(now % 1 * 1e6):06d} {os.getpid()} terminal step {json.dumps(what)}\n")

    for step in script:
        trace(step)
        if not alive[0] and step[0] != "exit":
            print("the program exited early", flush=True)
            break
        run(step)
        if missed:
            shown = " / ".join(line.strip() for line in said().splitlines() if line.strip())
            # Keep the whole last screen when a tour step missed. The
            # first 400 characters rarely include a dialog or status line.
            if console:
                for shot in script:
                    if shot[0] == "shot":
                        with open(os.path.splitext(shot[1])[0] + ".miss", "w", encoding="utf8") as f:
                            f.write(said())
                        break
            print(f"{missed[0]}; the screen says: {shown[:6000]}", flush=True)
            break
    expect_exit = script and script[-1][0] == "exit" and not missed
    if not expect_exit:
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    # The next scene may need what this one holds, such as a workspace's socket.
    deadline = time.time() + 5
    while time.time() < deadline:
        try:
            done, status = os.waitpid(pid, os.WNOHANG)
        except ChildProcessError:
            break
        if done:
            if expect_exit and status:
                sys.exit(f"program exited with status {os.waitstatus_to_exitcode(status)}")
            break
        time.sleep(0.05)
    else:
        if expect_exit:
            sys.exit("program closed its PTY but did not exit")
    if missed:
        sys.exit(3)


main()
