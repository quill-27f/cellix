"""#181 in a temporary profile: press an "Add to Chrome" button and see whether Cellix is handed
the extension's id, and whether Chromium installs or keeps anything itself.

    browser_store_button.py --local   a page of this script's own on 127.0.0.1 with the same button
                                      and a package URL, to prove the script before the real store
    browser_store_button.py --trial   no window: the server and profile are set up and taken down

One script that ends by itself within 90 s. The window is ordered behind everything, takes no
pointer and is never key (CELLIX_FIXTURE_QUIET), and closes 20 s after it first shows at the
latest. The fixture and every helper Chromium starts are one process group of this run's own, ended
by its number on any exit. Never touches a profile of the person's: it refuses a HOME that is
theirs, so it runs under scene_home.py. Writes target/hand/store-button.log and .result."""
import os, pwd, signal, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

for _sig in (signal.SIGTERM, signal.SIGHUP):
    signal.signal(_sig, lambda *_: sys.exit(143))
ID = "cbjddaobmdfhbfgdgjocbhklpmclcboe"
mode = sys.argv[1] if len(sys.argv) > 1 else ""


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/service/update2/crx"):
            body, kind = b"Cr24" + bytes(64), "application/x-chrome-extension"
        else:
            body = (b"<title>Word Counter</title><button onclick=\"location.href='/service/update2/crx"
                    b"?response=redirect&x=id%3D" + ID.encode() + b"%26installsource%3Dondemand%26uc'\">"
                    b"Add to Chrome</button>")
            kind = "text/html"
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


if mode not in ("--local", "--trial"):
    sys.exit("store-button: only --local (a page of this script's own) is allowed; the real Store "
             "is not covered")
if os.path.realpath(os.environ.get("HOME", "")) == os.path.realpath(pwd.getpwuid(os.getuid()).pw_dir):
    sys.exit("store-button: HOME is the person's own; run through harness/live/scene_home.py")
# Test hooks, so the clean-up is proved with stand-in programs and no window.
binary = os.environ.get("STORE_BUTTON_BIN", "desktop/target/debug/cellix-desktop")
cap = int(os.environ.get("STORE_BUTTON_CAP", "90"))
start = time.time()
env = {**os.environ, "CELLIX_FIXTURE_QUIET": "1"}
with tempfile.TemporaryDirectory() as work, ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    page = f"http://127.0.0.1:{server.server_port}/detail/word-counter/{ID}"
    if mode == "--trial":
        import urllib.request
        got = urllib.request.urlopen(page, timeout=3).read()
        assert b"Add to Chrome" in got, "the local page lacks the button"
        kind = urllib.request.urlopen(page.replace("/detail/word-counter/" + ID, "/service/update2/crx?x=id%3D" + ID),
                                      timeout=3).headers["Content-Type"]
        assert kind == "application/x-chrome-extension", kind
        assert os.path.exists(binary), "no Desktop build"
        print("store-button trial: server, page, package URL and profile folder ok; no window opened")
        server.shutdown()
        sys.exit(0)
    log = os.path.join("target", "hand", "store-button.log")
    os.makedirs(os.path.dirname(log), exist_ok=True)
    code = 1
    # The window and every helper Chromium starts belong to one process group of this run's own,
    # so ending the group ends them all, on a pass, a failure, a timeout or a signal. Nothing is
    # signalled by name.
    with open(log, "w") as out:
        child = subprocess.Popen(
            [binary, "--browser-fixture", os.path.realpath(work),
             page, "store-button"],
            env=env, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            code = child.wait(timeout=cap)
        except subprocess.TimeoutExpired:
            out.write(f"store-button: timed out after {cap} s\n")
            code = 124
        except BaseException:
            code = 130
            raise
        finally:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
            server.shutdown()
    text = open(log).read()
    print(text, end="")
    left = subprocess.run(["pgrep", "-f", os.path.realpath(work)], capture_output=True, text=True).stdout.split()
    print(f"store-button: exit {code}; processes still naming the scratch folder: {left or 'none'}")
    with open(os.path.join("target", "hand", "store-button.result"), "w") as f:
        f.write(f"{'pass' if code == 0 else 'fail'} exit={code}\n")
print(f"store-button: took {time.time() - start:.0f} s")
sys.exit(code)
