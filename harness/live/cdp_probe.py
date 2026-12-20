import base64, json, os, re, socket, struct, subprocess, sys, time, http.server, threading, urllib.request
class WS:
    def __init__(s, port, path):
        s.k = socket.create_connection(("127.0.0.1", port)); key = base64.b64encode(os.urandom(16)).decode()
        s.k.sendall(f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        buf = b""
        while b"\r\n\r\n" not in buf: buf += s.k.recv(1)
        s.n = 0
    def send(s, o):
        d = json.dumps(o).encode(); m = os.urandom(4); n = len(d)
        h = bytes([0x81]) + (bytes([0x80 | n]) if n < 126 else bytes([0x80 | 126]) + struct.pack(">H", n) if n < 65536 else bytes([0x80 | 127]) + struct.pack(">Q", n))
        s.k.sendall(h + m + bytes(b ^ m[i % 4] for i, b in enumerate(d)))
    def recv(s):
        def r(n):
            b = b""
            while len(b) < n: b += s.k.recv(n - len(b))
            return b
        h = r(2); n = h[1] & 127
        if n == 126: n = struct.unpack(">H", r(2))[0]
        elif n == 127: n = struct.unpack(">Q", r(8))[0]
        return json.loads(r(n))
    def call(s, method, **p):
        s.n += 1; s.send({"id": s.n, "method": method, "params": p})
        while True:
            m = s.recv()
            if m.get("id") == s.n: return m

def probe(port, url):
    tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json"))
    t = [x["id"] for x in tabs if x.get("url", "").startswith(url) and x["type"] == "page"][-1]
    def session(*steps):
        w = WS(port, f"/devtools/page/{t}"); out = []
        for m, p in steps:
            r = w.call(m, **p)
            if m == "Runtime.evaluate": out.append(r["result"]["result"].get("value"))
        w.k.close(); return out
    q = "matchMedia('(prefers-color-scheme: dark)').matches"
    ev = ("Runtime.evaluate", {"expression": q, "returnByValue": True})
    wait = ("Runtime.evaluate", {"expression": f"new Promise(r=>setTimeout(()=>r({q}),300))", "awaitPromise": True, "returnByValue": True})
    def media(v): return ("Emulation.setEmulatedMedia", {"media": "", "features": [{"name": "prefers-color-scheme", "value": v}]})
    empty = ("Emulation.setEmulatedMedia", {"media": "", "features": []})
    for label, steps in [("baseline", [ev]), ("A light", [media("light"), ev]), ("B after A", [ev]),
            ("C dark", [media("dark"), ev]), ("D after C", [ev]),
            ("H empty,dark", [empty, media("dark"), ev]), ("I after H", [ev]),
            ("J empty only", [empty, ev]), ("K after J", [ev]),
            ("L dark", [media("dark"), ev]), ("M after L", [ev]),
            ("N light", [media("light"), ev]), ("O after N", [ev]),
            ("P empty", [empty, ev]), ("Q after P", [ev])]:
        print("PROBE", label, session(*steps), flush=True); time.sleep(0.3)
