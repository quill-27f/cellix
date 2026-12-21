"""The page-check verbs against real Chromium: a known page at 390 px and in dark scheme.

The fake Transport the unit tests use cannot say whether Chromium really keeps an override
between actions, so this does, through the CLI, the server and Desktop, and reads the page's own
report of what it was told. Run by browser_flow.py (harness/x browser).
"""

import json
import re
import time
import struct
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


def prove(call, project, base, scheme_holds=True):
    """`call(*words, refuse=False, timeout=...)` runs `cellix browser ...` and returns its output.

    `scheme_holds` is whether the page keeps the colour scheme between actions. The terminal
    browser's Electron does not: its end of a DevTools session leaves the page light, so there
    the scheme is proved by what an action's own picture shows, not by reading the page after."""
    page = base + "/Galas/emulate"
    opened = call("open", page)
    tab = re.fullmatch(r"Tab (\d+)", opened).group(1)

    def read(**want):
        """What the page says, once it says `want` (a page tells of a change a moment after it
        happens, so a read at once can be of the page as it was)."""
        end = time.monotonic() + 4
        while True:
            said = report(call("--tab", tab, "read"))
            if all(said[k] == v for k, v in want.items()) or time.monotonic() > end:
                return said
            time.sleep(0.15)

    before = read()
    same = lambda a, b: a == b if scheme_holds else {**a, "dark": 0} == {**b, "dark": 0}
    # The page starts in whatever scheme the host is in: Desktop's own, which may be dark.
    assert before["touch"] == "false" and before["width"] != "390", before

    # Separate actions, as an agent makes them: each is a new DevTools session, so the
    # override has to be the tab's own state for any of this to hold.
    call("--tab", tab, "emulate", "size", "390", "844")
    call("--tab", tab, "emulate", "scheme", "light")
    if scheme_holds:
        assert read(dark="false")["dark"] == "false", "light is asked for even when the host is dark"
    call("--tab", tab, "capture", "full", str(project / "narrow-light.png"))
    assert max(pixel((project / "narrow-light.png").read_bytes(), 2, 2)) > 150, "a light page"
    call("--tab", tab, "emulate", "scheme", "dark")
    if scheme_holds:
        assert read(dark="true")["dark"] == "true", "dark is asked for again after light"
    call("--tab", tab, "scroll", "10")
    now = read(overflow="true", **({"dark": "true"} if scheme_holds else {}))
    assert now["width"] == "390" and (now["dark"] == "true" or not scheme_holds), now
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
    phone = read(touch="true", dpr="3")
    assert phone["dpr"] == "3" and phone["touch"] == "true", phone
    assert phone["dark"] == "true" or not scheme_holds, phone
    line = call("--tab", tab, "capture", "full", str(project / "phone-dark.png"))
    assert re.search(r"\b6\d\d × \d+ CSS px", line), line

    said = call("--tab", tab, "emulate", "reset")
    assert "load the page again" in said, said
    call("--tab", tab, "navigate", page)
    after = read()
    assert same(after, before), (before, after)
    light = project / "after-reset.png"
    call("--tab", tab, "capture", "full", str(light))
    if scheme_holds:
        host_dark = before["dark"] == "true"
        assert (max(pixel(light.read_bytes(), 2, 2)) < 60) == host_dark, "back to the host's own scheme"

    # A refused setting is an error, and leaves the page as it was.
    assert call("--tab", tab, "emulate", "size", "0", "800", refuse=True)
    assert same(read(), before)

    # The sweep: four cells, a manifest, a tab it opened and closed again.
    ids = lambda: sorted(t["id"] for t in json.loads(call("tabs")))
    tabs_before = ids()
    out = project / "sweep"
    call("sweep", page, "--out", str(out), "--sizes", "390x844,1000x700", timeout=90)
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
    assert same(read(), before), "the sweep left this tab alone"

    audits(call, base)
    call("--tab", tab, "close")


def audits(call, base):
    """The three audits on a page that is wrong on purpose (audit.html): 600 px of content, a
    stylesheet that is not there, a console error, pale words, a picture with no text and a block
    that arrives late and pushes the rest down."""
    page = base + "/Galas/audit"
    tab = re.fullmatch(r"Tab (\d+)", call("open", page)).group(1)
    time.sleep(1.0)
    try:
        said = call("--tab", tab, "audit", "failures")
        assert "error  fixture-error" in said, said
        assert re.search(r"request  404  /Galas/missing\.css|log-error  .*missing\.css", said), said
        assert "plain-log" not in said, "a plain log is not a failure: " + said

        call("--tab", tab, "emulate", "size", "390", "844")
        said = call("--tab", tab, "audit", "layout")
        assert "Overflow: the content is 600 px wide in 390 px" in said, said
        assert "wide" in said.split("\n")[1], said
        assert re.search(r"Layout shift: 0\.\d+ in [1-9]\d* shifts?", said), said
        assert "Timing:" in said, said

        # A phone lays the page out as wide as its content, so the page's own width says nothing
        # is wrong: the audit still compares with the 390 asked for.
        call("--tab", tab, "emulate", "size", "390", "844", "--dpr", "3", "--mobile", "--touch")
        call("--tab", tab, "navigate", page)
        time.sleep(1.0)
        said = call("--tab", tab, "audit", "layout")
        assert "Overflow: the content is" in said and "in 390 px" in said, said

        said = call("--tab", tab, "audit", "axe", timeout=60)
        assert re.search(r"critical  image-alt  1 element\b", said), said
        assert re.search(r"serious  color-contrast  1 element\b", said), said
        assert re.search(r"\n  p\s+\[\d+ \d+ \d+ \d+\]", said), said
    finally:
        call("--tab", tab, "emulate", "reset")
        call("--tab", tab, "close")
