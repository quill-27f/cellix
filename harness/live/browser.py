"""Exercise Desktop's real WebKit against loopback with two app launches."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import subprocess
import tempfile
import threading
import uuid
from pathlib import Path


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
        for state in ("Fresh", "Returning"):
            subprocess.run([binary, profile, url, state], check=True, timeout=30)
    finally:
        server.shutdown()
        subprocess.run([binary, profile, url, "remove"], check=True, timeout=15)
