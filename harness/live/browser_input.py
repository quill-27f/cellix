"""The same outside proof for the pixel terminal and Desktop browser."""

import re
import struct
import time
import zlib


def green_button(png):
    # Decode just enough of a Chromium RGB/RGBA PNG to locate a solid button
    # without asking the document or depending on any installed image package.
    width, height, depth, colour = struct.unpack_from(">IIBB", png, 16)
    assert png[:8] == b"\x89PNG\r\n\x1a\n" and depth == 8 and colour in (2, 6)
    size = 3 if colour == 2 else 4
    pos = 8
    data = bytearray()
    while pos < len(png):
        n, kind = struct.unpack_from(">I4s", png, pos)
        if kind == b"IDAT":
            data.extend(png[pos + 8 : pos + 8 + n])
        pos += 12 + n
    raw = zlib.decompress(data)
    last = bytearray(width * size)
    cursor = 0
    hits = []
    for y in range(height):
        mode = raw[cursor]
        cursor += 1
        row = bytearray(raw[cursor : cursor + len(last)])
        cursor += len(last)
        assert mode <= 4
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
        for x in range(width):
            if row[x * size : x * size + 3] == b"\x18\xb8\x7a":
                hits.append((x, y))
        if hits and y > hits[-1][1] + 2:
            break
    assert len(hits) > 100, "Missing green button in screenshot"
    return width, height, tuple(sum(v) // len(v) for v in zip(*hits))


def prove(call, folder):
    """Call cellix browser with an approved computer.html in the active tab."""
    start = time.monotonic()
    call("screenshot", "before.png")
    image = (folder / "before.png").read_bytes()
    split = time.monotonic()
    width, height, (x, y) = green_button(image)
    before = time.monotonic()
    call("click", str(x), str(y))
    print(
        "screenshot bytes",
        len(image),
        "capture ms",
        round(1000 * (split - start), 2),
        "click ms",
        round(1000 * (time.monotonic() - before), 2),
        flush=True,
    )
    text = call("read")
    assert f"width={width}" in text and f"height={height}" in text, text
    assert re.search(
        "target:mousedown:trusted.*target:mouseup:trusted.*target:click:trusted",
        text,
        re.S,
    ), text
    call("hover", "45", "36")
    assert "Apples" in call("read")
    call("click", "50", "98")
    call("type", "Kiwi")
    call("key", "cmd+a")
    call("type", "Pippin")
    call("key", "Return")
    text = call("read")
    for word in (
        "Packed Pippin",
        "fruit:focus:trusted",
        "fruit:input:trusted",
        "fruit:keydown:trusted:Enter",
    ):
        assert word in text, text
    call("click", str(x), str(y), "--count", "2", "--modifiers", "shift")
    call("click", str(x), str(y), "--button", "right")
    call("drag", "138", "154", "236", "154")
    text = call("read")
    assert (
        "target:dblclick:trusted:shift" in text
        and "target:contextmenu:trusted:right" in text
    ), text
    assert int(re.search(r"weight=(\d+)", text)[1]) > 80, text
    assert "synthetic" not in text, text
    ref = re.search(r"@e\d+", call("find", "Variety"))[0]
    call("form-input", ref, "Gala")
    button = next(
        line.split()[0]
        for line in call("tree", "--interactive").splitlines()
        if "Pack" in line
    )
    call("click", button)
    assert "Packed Gala" in call("read")
    call("zoom", "90", "190", "220", "250", "detail.png")
    assert green_button((folder / "detail.png").read_bytes())[:2] == (260, 120)
    call("scroll", "96", "208", "0", "50")
    call("wait", "0.2")
    text = call("read")
    assert "wheel:trusted" in text and int(re.search(r"scroll=(\d+)", text)[1]) > 0, (
        text
    )
    call("screenshot", "after.png")
    _, _, (xx, yy) = green_button((folder / "after.png").read_bytes())
    assert yy < y
    call("click", str(xx), str(yy))
    assert call("read").count("target:click:trusted") > text.count(
        "target:click:trusted"
    )
    # Older selectors still actuate the same trusted input path.
    call("fill", "#fruit", "Bra")
    call("type", "#fruit", "mley")
    call("click", "#submit")
    assert "Packed Bramley" in call("read")
    assert "Orchard is ready" in call("console")
    assert "Galas" in call("network")
    call("click", "#details")
    for action in ["read", "tree"]:
        assert "private-fixture" not in call(action)
    for args in [
        ("screenshot", "blocked.png"),
        ("zoom", "0", "0", "100", "100", "blocked.png"),
        ("click", "#protected"),
        ("click", str(width - 45), "64"),
    ]:
        assert "private" in call(*args, fail=True)
    assert not (folder / "blocked.png").exists()
    print("PASS trusted events, refs, crop and scrolled coordinates", flush=True)
