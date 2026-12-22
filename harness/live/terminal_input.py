"""Run through harness/guard.sh --gpu, with a built CLI and one or more server modes.
Use an isolated HOME and a dedicated terminal-browser daemon. Linux runs in
the disposable non-root Xvfb fixture, which has no user namespaces.
"""

from pathlib import Path
import tempfile, sys, os, time, subprocess, re, json, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, str(Path(__file__).resolve().parent))
import perf


class Page(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/Galas/missing.css":
            self.send_response(404)
            self.send_header("Content-type", "text/css")
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-type", "text/html")
        self.end_headers()
        name = {"/Galas/emulate": "emulate.html", "/Galas/audit": "audit.html"}.get(
            self.path, "computer.html"
        )
        self.wfile.write(Path(__file__).with_name(name).read_bytes())


server = ThreadingHTTPServer(("127.0.0.1", 0), Page)
threading.Thread(target=server.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{server.server_port}"
if len(sys.argv) < 3 or not all(
    m in ("process", "inproc", "local", "ssh") for m in sys.argv[2:]
):
    raise SystemExit("usage: terminal_input.py path/to/cellix process [inproc] [ssh]")
binary = Path(sys.argv[1]).absolute()
for mode in sys.argv[2:]:
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="cx-") as tmp:
        base = Path(tmp)
        for folder in ("h", "b", "c", "p", "t"):
            (base / folder).mkdir(mode=0o700)
        (base / "p/seed.txt").write_text("CHECK BROWSER\n")
        log = base / "events"
        notify = base / "b/terminal-browser"
        exe = (
            "/usr/local/bin/terminal-browser"
            if sys.platform == "linux"
            else "/opt/homebrew/bin/terminal-browser"
        )
        notify.write_text(f"""#!/bin/sh
echo "ARGS $@ PID=$$ SOCKET=$TERMINAL_BROWSER_TERMINAL_SOCKET tty=$(tty)" >>{log}
exec {exe} "$@" 2>>{log}
""")
        notify.chmod(0o755)
        env = dict(
            HOME=str(base / "h"),
            XDG_CACHE_HOME=str(base / "c"),
            TMPDIR=str(base / "t"),
            PATH=str(base / "b")
            + ":/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin",
            TERM="xterm-ghostty",
            TERM_PROGRAM="ghostty",
            SHELL="/bin/sh",
            LANG="en_US.UTF-8",
            CELLIX_SHELL_PATH="read",
            CELLIX_SCREEN_TEXT=str(base / "screen.txt"),
            CELLIX_APART="session",
            # "ssh" is the process server reached the way a remote machine is: Cellix runs in an
            # `ssh -tt` session (CELLIX_SSH_KEY, to the same machine) rather than on the pty.
            CELLIX_SERVER="process" if mode == "ssh" else mode,
        )
        for key in (
            "USER",
            "LOGNAME",
            "__CF_USER_TEXT_ENCODING",
            "DISPLAY",
            "XAUTHORITY",
            "DBUS_SESSION_BUS_ADDRESS",
        ):
            if key in os.environ and (
                sys.platform == "darwin"
                or key in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS")
            ):
                env[key] = os.environ[key]
        if sys.platform == "darwin":
            notify.write_text(
                notify.read_text().replace(
                    "exec /opt/homebrew",
                    'export TMPDIR="' + os.environ["TMPDIR"] + '"\nexec /opt/homebrew',
                )
            )
            env["CFFIXED_USER_HOME"] = env["HOME"]
            root = Path(exe).resolve().parent.parent
            binary_app = (
                root / "electron/terminal-browser.app/Contents/MacOS/terminal-browser"
            )
            d = subprocess.Popen(
                [
                    binary_app,
                    "--use-mock-keychain",
                    root / "browser/dist/main.js",
                    "--daemon",
                ],
                env={
                    **env,
                    "TMPDIR": os.environ["TMPDIR"],
                    "TERMINAL_BROWSER_DIST_ROOT": str(root),
                },
                cwd=base / "p",
            )
            time.sleep(0.8)
        else:
            root = Path("/opt/terminal-browser")
            d = subprocess.Popen(
                [
                    root / "electron/pixel",
                    "--no-sandbox",
                    root / "browser/dist/main.js",
                    "--daemon",
                ],
                env={**env, "TERMINAL_BROWSER_DIST_ROOT": str(root)},
                cwd=base / "p",
            )
            time.sleep(0.8)
        runner = str(binary)
        if mode == "ssh":
            import shlex

            assign = " ".join(f"{k}={shlex.quote(v)}" for k, v in env.items())
            wrapper = base / "b/ssh-cellix"
            wrapper.write_text(
                "#!/bin/sh\nexec ssh -tt -F /dev/null -i "
                + shlex.quote(os.environ["CELLIX_SSH_KEY"])
                + " -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=no"
                + " -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR tester@127.0.0.1 "
                + shlex.quote(
                    f"cd {shlex.quote(str(base / 'p'))} && exec env {assign} "
                    f"{shlex.quote(str(binary))} seed.txt"
                )
                + "\n"
            )
            wrapper.chmod(0o755)
            runner = str(wrapper)
        t = perf.Terminal(runner, ["seed.txt"], env, str(base / "p"))

        def call(*args, exe=str(binary), choice=None, fail=False, timeout=22):
            outfile = base / "out"
            with outfile.open("w") as f:
                p = subprocess.Popen(
                    [exe, *args], stdout=f, stderr=f, env=env, cwd=base / "p", text=True
                )
            until = time.monotonic() + timeout
            labels = {b"\r": "Don\u2019t allow", b"\x1b[D\r": "Allow once", "project": "Allow for this project"}
            pressed = 0.0
            while p.poll() is None and time.monotonic() < until:
                t.pump(0.02)
                if choice and "Allow browser access?" in t.said():
                    # The question's buttons take no press for a moment after it comes (#149),
                    # drawn dim until then, so press the button by its words, as a person
                    # does, and again if the question is still there.
                    if time.monotonic() - pressed > 0.35:
                        print("ASK", choice, flush=True)
                        x, y = t.painted_at(labels[choice], whole=True)
                        os.write(t.master, t.click((x + 1, int(y))))
                        pressed = time.monotonic()
                elif choice and pressed:
                    choice = None
            if p.poll() is None:
                p.kill()
                p.wait()
                raise AssertionError((args, t.said()[:3200]))
            output = outfile.read_text()
            print(mode, args, p.returncode, output[:190], flush=True)
            assert (p.returncode != 0) == fail, output
            return output

        try:
            assert t.until(lambda s: "CHECK BROWSER" in s)
            col = t.said().splitlines()[0].rindex("◍")
            os.write(t.master, t.click((col, 0)))
            assert t.until(lambda _: log.exists() and "SOCKET=" in log.read_text(), 6)
            env["TERMINAL_BROWSER_TERMINAL_SOCKET"] = re.search(
                r"SOCKET=(\S+)", log.read_text()
            )[1]

            def action(*words, **kw):
                return call("browser", *words, **kw)

            assert "declined" in action("open", url + "/deny", choice=b"\r", fail=True)
            # A broker reply can precede the frame which clears the question.
            # Wait for that frame before answering the next prompt.
            assert t.until(lambda s: "Allow browser access?" not in s)
            assert "Tab 2" in action("open", url + "/Galas", choice=b"\x1b[D\r")
            from browser_input import prove

            if not os.environ.get("ONLY_EMULATION"):
                prove(action, base / "p")
            # Once covered only the last document. Click the new permission
            # and verify the next tab opens without another decision.
            assert "Tab 3" in action("open", url + "/Galas", choice="project")
            assert "Tab 4" in action("open", url + "/Galas")
            sites = base / "h/.config/cellix/browser-sites"
            assert len(list(sites.glob("projects/*/*"))) == 1
            assert not any(p.is_file() for p in sites.iterdir())
            # The page checks, through the same terminal route: a known page at 390 px and in
            # dark scheme, kept across separate actions (each its own DevTools connection).
            if os.environ.get("PROBE"):
                action("open", url + "/Galas/emulate")
                from cdp_probe import probe

                info = json.loads(
                    subprocess.run([exe, "ls", "--json"], env=env, cwd=base / "p", capture_output=True, text=True).stdout
                )
                probe(info["browsers"][-1]["cdpPort"], url + "/Galas/emulate")
                raise SystemExit(0)
            from browser_emulation import prove as prove_emulation

            prove_emulation(
                lambda *words, refuse=False, timeout=22: action(
                    *words, fail=refuse, timeout=timeout
                ).strip(),
                base / "p",
                url,
                # Electron leaves a page light when a DevTools session ends.
                scheme_holds=False,
            )
            assert t.until(
                lambda s: any("Take over" in words for _, _, words in t.painted()), 2
            ), [(x, y, s) for x, y, s in t.painted() if "driv" in s]
            x, y = t.painted_at("Take over")
            print("Taking over", x, y, flush=True)
            os.write(t.master, t.click((x + 1, int(y))))
            t.pump(0.4)
            assert "took over" in action("read", fail=True)
            assert t.until(
                lambda s: (
                    "Site access" in s
                    or any("Site access" in text for _, _, text in t.painted())
                ),
                2,
            )
            print("PASS", mode, flush=True)
        finally:
            if "TERMINAL_BROWSER_TERMINAL_SOCKET" in env:
                info = subprocess.run(
                    [exe, "ls", "--json"],
                    env=env,
                    cwd=base / "p",
                    capture_output=True,
                    timeout=10,
                )
                if info.returncode == 0:
                    for browser in json.loads(info.stdout)["browsers"]:
                        if Path(browser["socket"]).is_relative_to(base / "h"):
                            subprocess.run(
                                [exe, "action", "--browser", browser["key"], "done"],
                                env=env,
                                cwd=base / "p",
                                timeout=10,
                            )
            t.stop()
            if d.poll() is None:
                d.terminate()
                try:
                    d.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    d.kill()
                    d.wait()
server.shutdown()
