"""Exercise Desktop's real WebKit against loopback with two app launches."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import subprocess
import tempfile
import threading
import uuid
from pathlib import Path


class Preview(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        self.send_response(200)
        self.send_header("Content-Type","text/html")
        self.send_header("Access-Control-Allow-Origin","*")
        self.end_headers()
        if self.path.startswith("/preview"):
            # Parser-initiated loads cannot be allowed through to the Mac.
            self.wfile.write(f"""<title>Loading</title><img src="{self.server.other}/image">
                <script>
                const origin="{self.server.other}";
                const socket=new WebSocket(origin.replace('http:', 'ws:')+"/socket");
                const xhr=new XMLHttpRequest();
                xhr.open("GET",origin+"/xhr");
                xhr.onload=()=>fetch(origin+"/api?fruit=pear")
                  .then(r=>r.text()).then(text=>document.title=text);
                xhr.send();
                </script>""".encode())
        else:
            self.wfile.write(b"Forwarded")


def check_preview(binary,profile):
    with (ThreadingHTTPServer(("127.0.0.1",0), Preview) as web,
          ThreadingHTTPServer(("127.0.0.1",0), Preview) as local,
          ThreadingHTTPServer(("127.0.0.1",0), Preview) as forwarded):
        web.other=f"http://127.0.0.1:{local.server_port}"
        for service in (web,local,forwarded):
            service.requests=[]
            threading.Thread(target=service.serve_forever,daemon=True).start()
        subprocess.run([binary,profile,f"http://127.0.0.1:{web.server_port}/preview","ports",
                        web.other,f"http://127.0.0.1:{forwarded.server_port}/"],check=True,timeout=22)
        for service in (web,local,forwarded):
            service.shutdown()
        assert not local.requests, local.requests
        assert sorted(forwarded.requests)==["/api?fruit=pear","/socket","/xhr"], forwarded.requests
        print("WebKit loaded the forwarded API and left the local listener alone")


class Orchard(BaseHTTPRequestHandler):
    def do_GET(self):
        returning = "test_orchard=yes" in self.headers.get("Cookie", "")
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Set-Cookie", "test_orchard=yes; Max-Age=86400; Path=/; HttpOnly")
        self.end_headers()
        title = "Returning" if returning else "Fresh"
        self.wfile.write(f"""<title>{title}</title><h1>Bramley</h1>
            <label for="kg">Weight</label><input id="kg">
            <input id="secret" type="password" value="unreadable">
            <button id="logout">Sign out</button>
            <button id="apply" onclick="document.getElementById('secret').remove();
                this.textContent='Packed '+document.getElementById('kg').value+' kg'">Apply</button>
            <div style="height:1800px"></div>
            <script>console.info("harvest");fetch("/fruit?q=private-query")</script>""".encode())


with tempfile.TemporaryDirectory() as work, ThreadingHTTPServer(("127.0.0.1", 0), Orchard) as server:
    binary = Path(work) / "browser"
    subprocess.run(["clang", "-framework", "AppKit", "-framework", "WebKit", "-fobjc-arc",
                    "-fblocks", "-mmacosx-version-min=14.0", "harness/live/browser.m",
                    "-o", binary], check=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    profile = str(uuid.uuid4())
    url = f"http://127.0.0.1:{server.server_port}/"
    try:
        check_preview(binary,profile)
        for state in ("Fresh", "Returning"):
            subprocess.run([binary, profile, url, state], check=True, timeout=30)
    finally:
        server.shutdown()
        subprocess.run([binary, profile, url, "remove"], check=True, timeout=15)
