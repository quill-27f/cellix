# Runs in the signed-in guest for the lifetime of one Vitrine console. It only greets and
# loads: Desktop sends the helper proper (console_main.py) over the console, because a guest's
# line editor limits the typed line this rides on.
import base64, os, subprocess, sys, termios, tty, zlib

saved = termios.tcgetattr(0)
try:
    tty.setraw(0)
    help = subprocess.run([sys.argv[2], "--help"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    mode = b"grid2;" if b"attach --stdio" in help.stdout else b"share;"
    os.write(1, b"\x1b]777;cellix;1;" + mode + sys.argv[1].encode() + b"\x1b\\")
    data = b""
    while b"\n" not in data and len(data) < 1048576:
        chunk = os.read(0, 65536)
        if not chunk:
            sys.exit()
        data += chunk
    line, data = data.split(b"\n", 1)
    if not line.startswith(b"#0:L"):
        sys.exit()
    exec(zlib.decompress(base64.b64decode(line[4:])), globals())
    run(data)
finally:
    termios.tcsetattr(0, termios.TCSANOW, saved)
    os.set_blocking(1, True)
    # Not while an abandoned writer may still be in the middle of a line.
    if not globals().get("abandoned"):
        os.write(1, b"0:q\n")
