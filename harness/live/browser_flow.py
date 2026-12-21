"""Drive a real project from the CLI through the server and Desktop to Chromium."""

import filecmp
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import threading
import time


class Orchard(BaseHTTPRequestHandler):
    def handle(self):
        try:
            super().handle()
        except ConnectionResetError:
            # Chromium can abandon an idle connection when its tab closes.
            if getattr(self, "raw_requestline", b""):
                raise

    def do_GET(self):
        if self.path == "/Galas/missing.css":
            self.send_response(404)
            self.send_header("Content-Type", "text/css")
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        if self.path == "/Galas/input":
            self.wfile.write(Path(__file__).with_name("computer.html").read_bytes())
            return
        if self.path == "/Galas/audit":
            self.wfile.write(Path(__file__).with_name("audit.html").read_bytes())
            return
        if self.path == "/Galas/emulate":
            self.wfile.write(Path(__file__).with_name("emulate.html").read_bytes())
            return
        self.wfile.write(
            f"""<title>Orchard</title><h1>{self.path}</h1>
          <label for="kg">Weight</label><input id="kg">
          <button id="apply" onclick="this.textContent='Packed '+kg.value">Apply</button>
          <script>console.info('harvest')</script>""".encode()
        )


if sys.argv[1:]:
    with ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Orchard) as fixture:
        fixture.serve_forever()
    sys.exit(0)

home = Path(os.environ["HOME"])
assert home.parent.name.startswith("cx-visual-") and home.name == "home"
# Give both Desktop launches the same tested
# CLI beside them, independent of HOME or login-shell changes to PATH.
# Cargo can replace the build output with an identical file on macOS.
pair = Path("target/browser-handoff").resolve()
pair.mkdir(exist_ok=True)
for source in (Path("target/debug/cellix"), Path("desktop/target/debug/cellix-desktop")):
    dest = pair / source.name
    if not dest.is_symlink() and dest.is_file() and (
        dest.samefile(source) or filecmp.cmp(source, dest, shallow=False)
    ):
        continue
    dest.unlink(missing_ok=True)
    os.link(source, dest)
binary = pair / "cellix"
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = sock.getsockname()[1]
url = f"http://127.0.0.1:{port}"
close = home / "close-browser"


def finish(child):
    if child.poll() is not None:
        raise AssertionError(f"Desktop exited early with {child.returncode}")
    close.touch()
    try:
        assert child.wait(timeout=10) == 0
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        close.unlink()


desktop = subprocess.Popen(
    [pair / "cellix-desktop", "--visual=browser-flow"],
    env=dict(os.environ, CELLIX_FIXTURE_PORT=str(port), CELLIX_VISUAL_CLOSE=close),
)
preview = None
try:
    end = time.monotonic() + 16
    ready = home / "ready"
    while not ready.exists() or not ready.stat().st_size:
        assert desktop.poll() is None and time.monotonic() < end, (
            "Desktop did not open the project"
        )
        time.sleep(0.05)
    project = Path(ready.read_text())
    assert project.resolve().is_relative_to(home.parent.resolve())

    def call(*args, refuse=False, timeout=12):
        result = subprocess.run(
            [binary, "browser", *args],
            cwd=project,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        assert bool(result.returncode) == refuse, (
            args,
            result.stderr,
            result.stdout[:240],
        )
        return (result.stderr if refuse else result.stdout).strip()

    assert call("tabs") == "[]"
    assert "blocked" in call("open", "https://login.example.com/", refuse=True)
    preview = subprocess.Popen(
        [
            binary,
            "browser",
            "preview",
            url + "/Galas",
            "--",
            sys.executable,
            "-I",
            Path(__file__).resolve(),
            str(port),
        ],
        cwd=project,
        start_new_session=True,
    )
    end = time.monotonic() + 15
    while True:
        assert preview.poll() is None and time.monotonic() < end, (
            "The preview did not open"
        )
        time.sleep(0.25)
        status = subprocess.run(
            [binary, "browser", "tabs"],
            cwd=project,
            capture_output=True,
            text=True,
            timeout=8,
        )
        if status.returncode == 0 and '"id":1' in status.stdout:
            break
    assert "Galas" in call("read")
    assert call("open", url + "/Bramley") == "Tab 2"
    assert "Bramley" in call("read")
    assert "Galas" in call("--tab", "1", "read")
    assert "heading" in call("tree")
    assert "#kg" in call("find", "Weight")
    call("fill", "#kg", "3")
    call("type", "#kg", "2")
    call("click", "#apply")
    assert "Packed 32" in call("read")
    assert "harvest" in call("console")
    assert "Galas" in call("network")
    call("scroll", "70")
    call("screenshot", "fruit.png")
    assert (project / "fruit.png").read_bytes().startswith(b"\x89PNG")
    assert call("--tab", "2", "select") == "Tab 2"
    assert call("navigate", url + "/Cox") == "Tab 2"
    assert "Cox" in call("read")
    assert call("navigate", url + "/Cox#weight") == "Tab 2"
    assert call("close") == "Closed tab 2"
    assert "Packed 32" in call("read")
    legacy = subprocess.run(
        [binary, "open", url + "/legacy"],
        cwd=project,
        text=True,
        capture_output=True,
        timeout=10,
    )
    assert legacy.returncode == 0 and "Opened Tab 3" in legacy.stdout, legacy
    assert "legacy" in call("read")
    assert call("close") == "Closed tab 3"
    assert "existing tab" in call("--tab", "2", "read", refuse=True)
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from browser_input import prove

    assert call("open", url + "/Galas/input") == "Tab 4"
    prove(lambda *args, fail=False: call(*args, refuse=fail), project)
    from browser_emulation import prove as prove_emulation

    prove_emulation(call, project, url)
    print(
        "Preview, tabs, targeted actions, console, network and PNG passed through Desktop"
    )
    print("A page at 390 px and in dark scheme, kept across actions, swept and reset, passed")
finally:
    for child in (preview, desktop):
        if child is None or child.poll() is not None:
            continue
        if child is preview:
            os.killpg(child.pid, signal.SIGTERM)
        else:
            finish(child)
            continue
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()

# Open in Desktop starts the installed app with a folder and URL when
# this workspace has no Desktop view. Exercise those same arguments
# with the visual build's ephemeral Chromium store and the CLI beside it.
arrived = threading.Event()


class Handoff(Orchard):
    def do_GET(self):
        super().do_GET()
        if self.path == "/from-terminal?fruit=pear":
            arrived.set()


with ThreadingHTTPServer(("127.0.0.1", 0), Handoff) as fixture:
    threading.Thread(target=fixture.serve_forever, daemon=True).start()
    project = home / "From terminal"
    project.mkdir()
    url = f"http://127.0.0.1:{fixture.server_port}/from-terminal?fruit=pear"
    desktop = subprocess.Popen(
        [pair / "cellix-desktop", "--browser", project, url],
        env=dict(os.environ, SHELL="/bin/sh", CELLIX_VISUAL_CLOSE=close),
    )
    try:
        assert arrived.wait(16), (
            f"Desktop did not show the handoff page (exit {desktop.poll()})"
        )
        print("Open in Desktop reached the original page through Chromium")
    finally:
        fixture.shutdown()
        finish(desktop)
