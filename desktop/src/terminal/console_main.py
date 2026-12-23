# The Vitrine console's helper proper. Desktop sends it over the console (`#0:L`) after the
# loader (console.py, the typed line) has greeted, and it runs in the loader's namespace.
# Only the outer tty carries frames. Every child sees its own normal tty.
import base64, collections, fcntl, json, os, pty, select, socket, struct, sys, termios, threading, time, tty

channels = {}
children = {}
pending = {}
# Port channels: a socket to this guest's own loopback, never a PTY. `socks`
# holds each one's state; `Sock.live` is False while it waits for a free slot.
socks = {}
MAX_SOCKETS = 32
WINDOW = 262144
WINDOW_MOST = 4194304
EARLY_MOST = 2097152
HELD = 1048576
# The outer tty is one shared line. Terminals and attach channels (and every control line) go
# ahead of port bytes, and a stalled reader never blocks the loop that hears Desktop: a thread of
# its own writes, blocking, on a handle of its own, and each side queues whole lines for it.
# (A non-blocking write polled by select moved ~115 KB/s on a pty that does 150 MB/s: the pty
# wakes a blocked writer at once and a select-for-writing late.)
lines = (collections.deque(), collections.deque())
held = [0, 0]
cv = threading.Condition()
gone = []
stop = []
abandoned = []

def send(data, low=False):
    n = 1 if low else 0
    with cv:
        lines[n].append(data)
        held[n] += len(data)
        cv.notify()

def writer():
    while True:
        with cv:
            while not lines[0] and not lines[1]:
                if stop:
                    return
                cv.wait()
            n = 0 if lines[0] else 1
            data = lines[n].popleft()
            held[n] -= len(data)
        try:
            while data:
                data = data[os.write(1, data):]
        except OSError:
            gone.append(1)
            return

class Sock:
    def __init__(self, port):
        self.port = port
        self.sock = None
        self.credit = WINDOW
        self.early = bytearray()
        self.pending = bytearray()
        self.eof = False
        self.rdone = False
        self.shut = False

    def live(self):
        return self.sock is not None

def size(fd, dimensions):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("4H", *dimensions))

def close(key):
    fd = channels.pop(key)
    pending.pop(fd, None)
    os.close(fd)

def start(key, dimensions, args):
    pid, fd = pty.fork()
    if not pid:
        try:
            if args and args[0] == "attach":
                tty.setraw(0, termios.TCSANOW)
            else:
                termios.tcsetattr(0, termios.TCSANOW, saved)
            if args:
                if args[0] == "shell":
                    os.chdir(os.path.expanduser(args[1]))
                    shell = os.environ.get("SHELL") or "/bin/sh"
                    os.execl(shell, shell, "-l")
                args[-1] = os.path.expanduser(args[-1])
                os.execvp(sys.argv[2], [sys.argv[2]] + args)
            os.execvp(sys.argv[2], sys.argv[2:])
        finally:
            os._exit(127)
    if args and args[0] == "attach":
        # The first frame can already be in the outer input buffer. Disable
        # echo on the child before writing a byte to it.
        tty.setraw(fd, termios.TCSANOW)
    # Serialize the initial size with resize frames on the same descriptor.
    size(fd, dimensions)
    os.set_blocking(fd, False)
    channels[key] = fd
    children[pid] = key

def connect(port, left=0.2):
    # Both loopbacks, hard-coded, never a name: Vite and Node often listen on
    # ::1 alone, and ssh's "localhost" finds them. `left` is what the caller's turn has left.
    end = time.monotonic() + left
    for family, host in ((socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")):
        if family == socket.AF_INET6 and end - time.monotonic() <= 0.005:
            break
        try:
            s = socket.socket(family, socket.SOCK_STREAM)
        except OSError:
            continue
        try:
            s.settimeout(max(0.005, min(0.2, end - time.monotonic())))
            s.connect((host, port))
            s.setblocking(False)
            return s
        except OSError:
            s.close()
    return None

def sock_end(key, how):
    st = socks.pop(key, None)
    if st is None:
        return
    if st.sock:
        try:
            if how == "lost":
                st.sock.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            st.sock.close()
        except OSError:
            pass
    if how:
        # Behind the data and the end already queued for this connection, which wait in the
        # same line: a reply must reach Desktop whole before its end does.
        send(key + b":!" + how.encode() + b"\n", True)

ADMIT_SECONDS = 0.2

def waiting():
    """Whether a connection waits and a slot is free for it."""
    live = sum(1 for st in socks.values() if st.live())
    return live < MAX_SOCKETS and live < len(socks)

def admit():
    """Gives free slots to the connections that wait, oldest first, each tried once. Called once
    for a turn of the loop, after the controls are answered, with one budget for the whole of
    it whatever it holds: opens and closes only change what waits, and a connection the budget
    did not reach waits for the next turn. A refusal ends only its own connection."""
    end = time.monotonic() + ADMIT_SECONDS
    for key in list(socks):
        st = socks.get(key)
        if st is None or st.live():
            continue
        if sum(1 for s in socks.values() if s.live()) >= MAX_SOCKETS:
            return
        left = end - time.monotonic()
        if left <= 0.02:
            return
        st.sock = connect(st.port, left)
        if st.sock is None:
            sock_end(key, "refused")
            continue
        if st.early:
            st.pending.extend(st.early)
            st.early = bytearray()

def sock_input(key, st, op, data):
    if op == b"i":
        buf = st.pending if st.live() else st.early
        buf.extend(base64.b64decode(data))
        # Early bytes wait for a free socket: each connection's and all of them together are
        # kept to a bound, so many waiting connections cannot fill the guest's memory.
        waiting = sum(len(s.early) for s in socks.values())
        if len(buf) > 16777216 or (not st.live() and waiting > EARLY_MOST):
            sock_end(key, "lost")
    elif op == b"e":
        st.eof = True
    elif op == b"a":
        st.credit = min(st.credit + int(data), WINDOW_MOST)
    elif op == b"x":
        sock_end(key, "")

def handle(line):
    key, data = line[1:].split(b":", 1)
    op, data = data[:1], data[1:]
    if key in socks:
        sock_input(key, socks[key], op, data)
    elif op == b"t":
        port = json.loads(base64.b64decode(data)).get("port")
        if key in channels or not isinstance(port, int) or isinstance(port, bool) or not 0 < port < 65536:
            send(key + b":!bad\n")
            return
        socks[key] = Sock(port)
    elif op == b"o":
        start(key, *json.loads(base64.b64decode(data)))
    elif op == b"p":
        send(b"0:p\n")
    elif key in channels:
        fd = channels[key]
        if op == b"r":
            size(fd, json.loads(base64.b64decode(data)))
        if op == b"i":
            buf = pending.setdefault(fd, bytearray())
            buf.extend(base64.b64decode(data))
            if len(buf) > 16777216:
                close(key)
        if op == b"x":
            close(key)

def pump_pty(readable, writable):
    for key, fd in list(channels.items()):
        try:
            if fd in readable and held[0] < HELD:
                chunk = os.read(fd, 16384)
                if not chunk:
                    close(key)
                    continue
                send(key + b":" + base64.b64encode(chunk) + b"\n")
            if fd in writable:
                buf = pending[fd]
                del buf[:os.write(fd, buf)]
                if not buf:
                    del pending[fd]
        except BlockingIOError:
            pass
        except OSError:
            close(key)
    for pid, key in list(children.items()):
        if key not in channels:
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                del children[pid]
                code = os.WEXITSTATUS(status) if os.WIFEXITED(status) else -1
                send(key + b":!" + str(code).encode() + b"\n")

def pump_socks(readable, writable):
    for key, st in list(socks.items()):
        if not st.live() or key not in socks:
            continue
        fd = st.sock.fileno()
        try:
            if fd in writable and st.pending:
                del st.pending[:st.sock.send(st.pending)]
            if st.eof and not st.pending and not st.shut:
                st.sock.shutdown(socket.SHUT_WR)
                st.shut = True
            if fd in readable and not st.rdone and st.credit > 0 and held[1] < HELD:
                chunk = st.sock.recv(min(16384, st.credit))
                if chunk:
                    st.credit -= len(chunk)
                    send(key + b":" + base64.b64encode(chunk) + b"\n", True)
                else:
                    st.rdone = True
                    send(key + b":.\n", True)
            if st.rdone and st.shut:
                sock_end(key, "closed")
        except BlockingIOError:
            pass
        except OSError:
            # A reset or a broken pipe is not a clean end: the page must see a failure.
            sock_end(key, "lost")

def loop(data):
    last = time.monotonic()
    # What came in with the loader may already hold whole lines (the first open): they are
    # handled now, not after the next read.
    data = feed(data)
    if data is None:
        return
    while time.monotonic() - last < 90:
        want = list(channels.values()) if held[0] < HELD else []
        wants = [fd for fd in pending]
        for st in socks.values():
            if st.live():
                if not st.rdone and st.credit > 0 and held[1] < HELD:
                    want.append(st.sock.fileno())
                if st.pending:
                    wants.append(st.sock.fileno())
        if gone:
            return
        # Reading from a channel waits while its queue is full: look again soon.
        full = held[0] >= HELD or held[1] >= HELD
        readable, writable, _ = select.select([0, *want], wants, [], 0.02 if full or waiting() else 1)
        pump_pty(readable, writable)
        pump_socks(readable, writable)
        # Input first: everything readable on the console is read and handled, controls and
        # opens alike, before any connection is admitted, so a quit never stands behind a
        # connect however many reads precede it. Admission is idle work.
        for _ in range(64):
            if 0 not in readable:
                break
            chunk = os.read(0, 16384)
            if not chunk:
                return
            last = time.monotonic()
            data += chunk
            data = feed(data)
            if data is None or len(data) > 65536:
                return
            readable = select.select([0], [], [], 0)[0]
        if 0 not in readable and waiting():
            admit()

def feed(data):
    """Handles each complete line in `data`; returns the partial tail, or None to end."""
    # A quit is read before any open: a console that is ending is not made to connect first.
    if b"#0:q\n" in data and any(l == b"#0:q" for l in data.split(b"\n")[:-1]):
        return None
    while b"\n" in data:
        line, data = data.split(b"\n", 1)
        if line == b"#0:q" or not line.startswith(b"#"):
            return None
        try:
            handle(line)
        except (ValueError, TypeError, AttributeError):
            # A line we can't read is dropped; it never ends the other channels.
            pass
    return data

def run(data):
    writer_thread = threading.Thread(target=writer, daemon=True)
    writer_thread.start()
    try:
        loop(data)
    finally:
        # Ends what the helper carries before it says it has gone: sockets closed without
        # admitting any that waited, then the writer sends what is queued and ends, so the
        # loader's last word is the last on the line.
        for key in list(socks):
            st = socks.pop(key)
            if st.sock:
                try:
                    st.sock.close()
                except OSError:
                    pass
        with cv:
            stop.append(1)
            cv.notify()
        # The writer drains and ends. If it cannot in time (a console that reads nothing) it is
        # abandoned: the loader then writes no last word of its own, which would land in the
        # middle of the writer's line, and Desktop gives up waiting for it.
        writer_thread.join(5)
        if writer_thread.is_alive():
            abandoned.append(1)
