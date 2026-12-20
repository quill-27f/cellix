"""The page-check verbs against real Chromium: a known page at 390 px and in dark scheme.

The fake Transport the unit tests use cannot say whether Chromium really keeps an override
between actions, so this does, through the CLI, the server and Desktop, and reads the page's own
report of what it was told. Run by browser_flow.py (harness/x browser).
"""

import json
import re
import struct
import subprocess
import zlib
from pathlib import Path


def pixel(png, x, y):
    """The RGB at (x, y) of an 8-bit Chromium PNG, with nothing but the standard library."""
    width, _, depth, colour = struct.unpack_from(">IIBB", png, 16)
    assert depth == 8 and colour in (2, 6), (depth, colour)
    size = 3 if colour == 2 else 4
    pos, data = 8, bytearray()
    while pos < len(png):
        n, kind = struct.unpack_from(">I4s", png, pos)
        if kind == b"IDAT":
            data.extend(png[pos + 8 : pos + 8 + n])
        pos += 12 + n
    raw = zlib.decompress(data)
    last, cursor = bytearray(width * size), 0
    for row_y in range(y + 1):
        mode = raw[cursor]
        cursor += 1
        row = bytearray(raw[cursor : cursor + len(last)])
        cursor += len(last)
        for i in range(len(row)):
            a = row[i - size] if i >= size else 0
            b = last[i]
            c = last[i - size] if i >= size else 0
            if mode == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                value = a if pa <= pb and pa <= pc else b if pb <= pc else c
            else:
                value = (0, a, b, (a + b) // 2)[mode]
            row[i] = (row[i] + value) & 255
        last = row
    return tuple(last[x * size : x * size + 3])


def report(text):
    """What the fixture page says, as a dict: width=390 dark=true ..."""
    found = re.search(r"width=\S+ dark=\S+ overflow=\S+ dpr=\S+ touch=\S+", text)
    assert found, text
    return dict(pair.split("=") for pair in found.group(0).split())


def prove(call, project, binary, base):
    page = base + "/Galas/emulate"
    opened = call("open", page)
    tab = re.fullmatch(r"Tab (\d+)", opened).group(1)

    def read():
        return report(call("--tab", tab, "read"))

    before = read()
    # The page starts in whatever scheme the host is in: Desktop's own, which may be dark.
    assert before["touch"] == "false" and before["width"] != "390", before

    # Separate actions, as an agent makes them: each is a new DevTools session, so the
    # override has to be the tab's own state for any of this to hold.
    call("--tab", tab, "emulate", "size", "390", "844")
    call("--tab", tab, "emulate", "scheme", "light")
    assert read()["dark"] == "false", "light is asked for even when the host is dark"
    call("--tab", tab, "emulate", "scheme", "dark")
    call("--tab", tab, "scroll", "10")
    now = read()
    assert now["width"] == "390" and now["dark"] == "true", now
    assert now["overflow"] == "true", "the 600 px bar overflows a 390 px page"

    # The whole page is as wide as its content: a picture wider than the size is the overflow.
    shot = project / "narrow-dark.png"
    line = call("--tab", tab, "capture", "full", str(shot))
    assert re.search(r"\b600 × \d+ CSS px", line), line
    png = shot.read_bytes()
    assert png.startswith(b"\x89PNG"), "not a picture"
    assert max(pixel(png, 2, 2)) < 60, ("dark page, dark pixels", pixel(png, 2, 2))

    # A phone: touch, 3x and the mobile layout. Chromium lays an overflowing page out at its
    # content's width there, as a phone does, so the page cannot see its own overflow.
    said = call("--tab", tab, "emulate", "size", "390", "844", "--dpr", "3", "--mobile", "--touch")
    assert "load the page again" in said, said
    call("--tab", tab, "navigate", page)
    phone = read()
    assert phone["dpr"] == "3" and phone["touch"] == "true" and phone["dark"] == "true", phone
    line = call("--tab", tab, "capture", "full", str(project / "phone-dark.png"))
    assert re.search(r"\b6\d\d × \d+ CSS px", line), line

    said = call("--tab", tab, "emulate", "reset")
    assert "load the page again" in said, said
    call("--tab", tab, "navigate", page)
    after = read()
    assert after == before, (before, after)
    light = project / "after-reset.png"
    call("--tab", tab, "capture", "full", str(light))
    host_dark = before["dark"] == "true"
    assert (max(pixel(light.read_bytes(), 2, 2)) < 60) == host_dark, "back to the host's own scheme"

    # A refused setting is an error, and leaves the page as it was.
    assert call("--tab", tab, "emulate", "size", "0", "800", refuse=True)
    assert read() == before

    # The sweep: four cells, a manifest, a tab it opened and closed again.
    ids = lambda: sorted(t["id"] for t in json.loads(call("tabs")))
    tabs_before = ids()
    out = project / "sweep"
    run = subprocess.run(
        [binary, "browser", "sweep", page, "--out", out, "--sizes", "390x844,1000x700"],
        cwd=project,
        capture_output=True,
        text=True,
        timeout=90,
    )
    assert run.returncode == 0, (run.stdout, run.stderr)
    manifest = json.loads((out / "manifest.json").read_text())
    assert manifest["ok"] and len(manifest["cells"]) == 4, manifest
    for cell in manifest["cells"]:
        png = Path(cell["file"]).read_bytes()
        width = struct.unpack_from(">I", png, 16)[0]
        asked = int(cell["size"].split("x")[0])
        assert width >= asked, cell
        # Only the phone-sized cell is narrower than the page's 600 px bar.
        assert cell["overflows"] == (asked < 600), cell
        dark = max(pixel(png, 2, 2)) < 60
        assert dark == (cell["scheme"] == "dark"), cell
    assert ids() == tabs_before, "the sweep's tab is closed"
    assert read() == before, "the sweep left this tab alone"
    call("--tab", tab, "close")
