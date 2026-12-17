"""Exercise Desktop's real Chromium against loopback with disposable profiles."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import subprocess
import tempfile
import threading
from pathlib import Path


class Preview(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        self.send_response(200)
        self.send_header(
            "Content-Type",
            "application/javascript" if self.path == "/worker.js" else "text/html",
        )
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        if self.path == "/worker.js":
            # A worker has no window or page bridge. Its raw socket must
            # never reach the competing service on this computer.
            self.wfile.write(
                f"""let socket=new WebSocket("{self.server.other.replace("http:", "ws:")}/worker");
                socket.onerror=()=>postMessage("done")""".encode()
            )
        elif self.path.startswith("/preview"):
            # Parser-initiated loads cannot be allowed through to the Mac.
            self.wfile.write(
                f"""<title>Loading</title><img src="{self.server.other}/image">
                <script>
                const finished=new Promise(resolve=>new Worker("/worker.js").onmessage=resolve);
                const origin="{self.server.other}";
                const socket=new WebSocket(origin.replace('http:', 'ws:')+"/socket");
                const xhr=new XMLHttpRequest();
                xhr.open("GET",origin+"/xhr");
                xhr.onload=()=>fetch(origin+"/api?fruit=pear")
                  .then(r=>r.text()).then(async text=>{{await finished;document.title=text;}});
                xhr.send();
                </script>""".encode()
            )
        else:
            self.wfile.write(b"Forwarded")


def check_preview(binary, profile):
    with (
        ThreadingHTTPServer(("127.0.0.1", 0), Preview) as web,
        ThreadingHTTPServer(("127.0.0.1", 0), Preview) as local,
        ThreadingHTTPServer(("127.0.0.1", 0), Preview) as forwarded,
    ):
        web.other = f"http://127.0.0.1:{local.server_port}"
        for service in (web, local, forwarded):
            service.requests = []
            threading.Thread(target=service.serve_forever, daemon=True).start()
        subprocess.run(
            [
                binary,
                "--browser-fixture",
                profile,
                f"http://127.0.0.1:{web.server_port}/preview",
                "ports",
                web.other,
                f"http://127.0.0.1:{forwarded.server_port}/",
            ],
            check=True,
            timeout=22,
        )
        for service in (web, local, forwarded):
            service.shutdown()
        assert not local.requests, local.requests
        assert sorted(forwarded.requests) == ["/api?fruit=pear", "/socket", "/xhr"], (
            forwarded.requests
        )
        print("Chromium loaded the forwarded API and left the local listener alone")


class Private(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        returning = "session=ripe-apricot-Z830" in self.headers.get("Cookie", "")
        if self.path == "/sentinel":
            self.send_response(200)
            self.send_header("Set-Cookie", "local_only=nectarine; Max-Age=3600; HttpOnly; Path=/")
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(b"<title>Local profile</title>")
            return
        if self.path.endswith("/file"):
            assert returning
            self.send_response(200)
            self.send_header("Content-Disposition", 'attachment; filename="apricot.txt"')
            self.send_header("Content-Type", "application/octet-stream")
            self.end_headers()
            self.wfile.write(b"ripe-apricot-Z830" * 20000)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        if not returning:
            self.send_header("Set-Cookie", "session=ripe-apricot-Z830; HttpOnly; Path=/")
        self.end_headers()
        title = "Signed in" if returning else "Sign in"
        self.wfile.write(f"<h1>{title}</h1>".encode())
        self.wfile.write(b"""<script>
            const req = indexedDB.open('orchard', 1);
            req.onupgradeneeded = () => req.result.createObjectStore('fruit');
            req.onsuccess = () => {
                const tx = req.result.transaction('fruit', 'readwrite');
                const store = tx.objectStore('fruit');
                const read = store.get('pear');
                read.onsuccess = () => {
                    const title = document.querySelector("h1").textContent;
                    const local = localStorage.getItem('fruit');
                    const valid = title === "Signed in"
                        ? read.result === "apricot-Z830" && local === "peach-Z830"
                        : read.result === undefined && local === null;
                    localStorage.setItem('fruit', 'peach-Z830');
                    store.put('apricot-Z830', 'pear');
                    tx.oncomplete = () => { document.title = valid ? title : "Bad storage"; };
                };
            };
        </script>""")


def check_private(binary):
    home = Path.home().resolve()
    assert home.parent.name.startswith("cx-visual-") and home.name == "home"
    # The controller stands in for a remote profile, held only in memory.
    # Start a new Desktop for each visit and deliberately omit the snapshot
    # the third time. An accidentally persistent profile fails that visit.
    with (
        tempfile.TemporaryDirectory() as work,
        ThreadingHTTPServer(("127.0.0.1", 0), Private) as web,
    ):
        threading.Thread(target=web.serve_forever, daemon=True).start()
        profile = Path(work).resolve()
        url = f"http://peach-z830.localhost:{web.server_port}/private-z830"
        local = f"http://127.0.0.1:{web.server_port}/sentinel"
        subprocess.run([binary, "--browser-fixture", profile, local, "sentinel"], check=True, timeout=25)
        saved = b""
        markers = (b"peach-z830.localhost", b"private-z830", b"ripe-apricot-Z830")
        for step in ("private-first", "private-returning", "private-empty"):
            result = subprocess.run(
                [binary, "--browser-fixture", profile, url, step],
                input=saved if step == "private-returning" else b"",
                capture_output=True,
                timeout=25,
            )
            if result.returncode:
                raise RuntimeError(f"private browser failed at {step}: {result.stderr[-600:]}")
            saved = result.stdout.strip()
            assert b"ripe-apricot-Z830" in saved
            assert b"local_only" not in saved and b"nectarine" not in saved
            assert not any(m in result.stderr for m in markers)
            assert not (profile / "77276fac-53e7-4aae-a8bf-80ace4baca21").exists()
            assert not (profile / "chromium.log").exists()
            for base in (profile, home / "Library", home / "Downloads"):
                assert base == profile or base.resolve().is_relative_to(home)
                for file in base.rglob("*"):
                    if file.is_file() and not file.is_symlink():
                        data = file.read_bytes()
                        assert not any(m in data for m in markers), f"Private data in {file}"
        web.shutdown()
        print("Remote session cookie restored across relaunch only from the supplied snapshot")


class Orchard(BaseHTTPRequestHandler):
    def do_GET(self):
        returning = "test_orchard=yes" in self.headers.get("Cookie", "")
        self.send_response(200)
        if self.path == "/extension":
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(b"""<title>Checking</title><script>
            window.onload = () => {
                if (!document.documentElement.dataset.fixture) document.title = 'No extension';
            };</script>""")
            return
        if self.path == "/icon.svg":
            self.send_header("Content-Type", "image/svg+xml")
            self.end_headers()
            self.wfile.write(
                b"""<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="13" fill="green"/></svg>"""
            )
            return
        if self.path.startswith("/fruit"):
            self.end_headers()
            self.wfile.write(b"test cookie sent" if returning else b"no cookie")
            return
        self.send_header("Content-Type", "text/html")
        self.send_header("Cache-Control", "no-store")
        self.send_header(
            "Set-Cookie", "test_orchard=yes; Max-Age=86400; Path=/; HttpOnly"
        )
        self.end_headers()
        title = "Returning" if returning else "Fresh"
        self.wfile.write(
            f"""<title>{title}</title><link rel="icon" href="/icon.svg"><h1>Bramley</h1>
            <label for="kg">Weight</label><input id="kg">
            <input id="secret" type="password" value="unreadable">
            <button id="logout">Sign out</button>
            <button id="apply" onclick="document.getElementById('secret').remove();
                this.textContent='Packed '+document.getElementById('kg').value+' kg'">Apply</button>
            <button id="open" onclick="window.open('/popup')">Open</button>
            <button id="close" onclick="if(window.opener)window.close()">Close</button>
            <div id="parent"></div><div id="position">Scrolled to 0</div><div id="cookie"></div>
            <div style="height:1800px"></div>
            <script>
              console.info("harvest");
              document.querySelector('#parent').textContent=opener?'opener present':'no opener';
              onscroll=()=>document.querySelector('#position').textContent="Scrolled to "+scrollY;
              fetch("/fruit?q=private-query").then(r=>r.text()).then(t=>document.querySelector('#cookie').textContent=t);
            </script>""".encode()
        )


def check_extension(binary, url):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work).resolve()
        folder = root / "Unpacked test"
        folder.mkdir()
        (folder / "manifest.json").write_text(
            """{"manifest_version":3,"name":"Cellix fixture","version":"1.0",
            "action":{}, "background":{"service_worker":"worker.js"},
            "content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["page.js"],"run_at":"document_end"}]}"""
        )
        (folder / "worker.js").write_text(
            'chrome.runtime.onMessage.addListener((message, sender, reply) => reply(message+" ready"));'
            'chrome.action.onClicked.addListener(async tab => {'
            'const tabId=tab.id;await chrome.action.setBadgeText({tabId,text:"42"});'
            'chrome.tabs.sendMessage(tabId,"Clicked "+await chrome.action.getBadgeText({tabId}));});'
        )
        (folder / "page.js").write_text(
            'document.documentElement.dataset.fixture = "yes";'
            'chrome.runtime.onMessage.addListener(value => {document.title=value});'
            'chrome.runtime.sendMessage("Extension").then(text => document.title = text);'
        )
        (root / "profile").mkdir()
        for step in ("install", "restart", "isolation", "disable"):
            subprocess.run(
                [binary, "--browser-fixture", root / "profile", url, step, folder],
                check=True,
                timeout=30,
            )


with (
    tempfile.TemporaryDirectory() as work,
    ThreadingHTTPServer(("127.0.0.1", 0), Orchard) as server,
):
    binary = Path("desktop/target/debug/cellix-desktop").resolve()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    profile = str(Path(work).resolve())
    url = f"http://127.0.0.1:{server.server_port}/"
    try:
        check_preview(binary, profile)
        check_private(binary)
        check_extension(binary, url)
        with tempfile.TemporaryDirectory() as actions:
            subprocess.run(
                [binary, "--browser-fixture", str(Path(actions).resolve()), url, "Fresh", "action-toolbar"],
                check=True,
                timeout=30,
            )
        for state in ("inspect-retry", "Fresh", "Returning"):
            subprocess.run(
                [binary, "--browser-fixture", profile, url, state],
                check=True,
                timeout=30,
            )
    finally:
        server.shutdown()
