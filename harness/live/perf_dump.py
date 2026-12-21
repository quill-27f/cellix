"""What a binary wrote to its terminal, kept and read by action, for `PERF_DUMP=dir harness/x perf`.

The totals say a version sends more bytes; this says which action sends them and what the bytes
are. Perf writes a marker before each sampled input, and `by_action` splits the dump at them:
the bytes of each action, and for each kind of sequence (a kitty image's start or chunk, a
placement, a delete, a cursor move) how many there were and how big. `python3 -I
harness/live/perf_dump.py dir [action]` prints the table of every dump in `dir`, one binary per
file, named after the directory its binary is in."""
import collections
import os
import re
import sys
import time

MARK = b"\x00MARK "
END = b"\x00"
_SPLIT = re.compile(re.escape(MARK) + rb"(\w+)" + re.escape(END))
_SIZE = re.compile(rb"\x1b_Ga=t,[^;]*,s=(\d+),v=(\d+),")


def dump_file(directory, binary):
    """The file for one binary's output, named so two binaries' dumps sort apart."""
    name = f"{os.path.basename(os.path.dirname(binary))}-{time.time_ns()}.bin"
    return open(os.path.join(directory, name), "wb")


def marker(name):
    return MARK + name.encode() + END


def kind(piece):
    """What a piece after an ESC is: a kitty image's verb and flag, or its shape."""
    if piece.startswith(b"_G"):
        return b"_G" + piece[2:6]
    return re.sub(rb"[0-9]+", b"N", piece[:14])[:8]


def by_action(data):
    """{action: {"cycles", "bytes" (average per cycle), "kinds": {kind: (count, bytes)}}}."""
    pieces = _SPLIT.split(data)
    found = {}
    for at in range(1, len(pieces), 2):
        action, body = pieces[at].decode(), pieces[at + 1]
        entry = found.setdefault(action, {"cycles": 0, "total": 0,
                                          "kinds": collections.defaultdict(lambda: [0, 0])})
        entry["cycles"] += 1
        entry["total"] += len(body)
        for piece in body.split(b"\x1b")[1:]:
            counted = entry["kinds"][kind(piece)]
            counted[0] += 1
            counted[1] += len(piece) + 1
    return {action: {"cycles": e["cycles"], "bytes": e["total"] // e["cycles"],
                     "kinds": {k: (c // e["cycles"], b // e["cycles"])
                               for k, (c, b) in e["kinds"].items()}}
            for action, e in found.items()}


def image_sizes(data):
    """How many image transmissions of each pixel size: (width, height) -> count."""
    sizes = collections.Counter()
    for found in _SIZE.finditer(data):
        sizes[(int(found.group(1)), int(found.group(2)))] += 1
    return sizes


def main(argv):
    directory = argv[1]
    only = argv[2] if len(argv) > 2 else None
    for name in sorted(os.listdir(directory)):
        if not name.endswith(".bin"):
            continue
        with open(os.path.join(directory, name), "rb") as f:
            data = f.read()
        print(name, len(data), "bytes", image_sizes(data).most_common(3))
        for action, entry in by_action(data).items():
            if only and action != only:
                continue
            print(f"  {action}: {entry['cycles']} cycles, {entry['bytes']} bytes each")
            top = sorted(entry["kinds"].items(), key=lambda item: -item[1][1])[:6]
            for kind_, (count, size) in top:
                print(f"    {kind_.decode(errors='replace'):10} {count:4} {size:7}")


if __name__ == "__main__":
    main(sys.argv)
