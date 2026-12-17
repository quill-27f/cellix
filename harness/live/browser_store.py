"""Opt-in public Store proof. Never use a person's Chrome or Cellix profile."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import sys
import tempfile
import threading


class Site(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(b"<title>Loaded</title><p>Four apples from Orchard</p>")


with tempfile.TemporaryDirectory() as work, ThreadingHTTPServer(
    ("127.0.0.1", 0), Site
) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        subprocess.run(
            [
                "desktop/target/debug/cellix-desktop",
                "--browser-fixture",
                str(Path(work).resolve()),
                f"http://127.0.0.1:{server.server_port}/",
                "store",
                *sys.argv[1:],
            ],
            check=True,
        )
    finally:
        server.shutdown()
