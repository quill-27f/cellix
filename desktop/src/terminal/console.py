# Runs in the signed-in guest for the lifetime of one Vitrine console.
# Only the outer tty carries frames. Every child sees its own normal tty.
import base64, fcntl, json, os, pty, select, struct, sys, termios, time, tty

saved = termios.tcgetattr(0)
channels = {}
children = {}
pending = {}

def send(data):
    while data:
        data = data[os.write(1, data):]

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

def handle(line):
    key, data = line[1:].split(b":", 1)
    op, data = data[:1], data[1:]
    if op == b"o":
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

def loop():
    data = b""
    last = time.monotonic()
    while time.monotonic() - last < 90:
        readable, writable, _ = select.select([0, *channels.values()], pending, [], 1)
        for key, fd in list(channels.items()):
            try:
                if fd in readable:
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
        if 0 in readable:
            chunk = os.read(0, 16384)
            if not chunk:
                return
            last = time.monotonic()
            data += chunk
            while b"\n" in data:
                line, data = data.split(b"\n", 1)
                if line == b"#0:q" or not line.startswith(b"#"):
                    return
                handle(line)
            if len(data) > 65536:
                return

try:
    tty.setraw(0)
    import subprocess
    help = subprocess.run([sys.argv[2], "--help"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    mode = b"grid;" if b"attach --stdio" in help.stdout else b"share;"
    send(b"\x1b]777;cellix;1;" + mode + sys.argv[1].encode() + b"\x1b\\")
    loop()
finally:
    termios.tcsetattr(0, termios.TCSANOW, saved)
    send(b"0:q\n")
