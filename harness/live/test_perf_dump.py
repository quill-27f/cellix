"""A perf dump splits at its markers, into each action's bytes and what the bytes are."""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import perf_dump

IMAGE = b"\x1b_Ga=t,f=24,o=z,t=d,q=2,i=1,s=1275,v=50,m=1;AAAA\x1b\\"
CHUNK = b"\x1b_Gm=1,q=2;BBBBBBBB\x1b\\"
PLACE = b"\x1b_Ga=p,i=1;\x1b\\"
MOVE = b"\x1b[4;9H"


class PerfDump(unittest.TestCase):
    def dump(self):
        return (b"before any marker"
                + perf_dump.marker("typing") + IMAGE + CHUNK + CHUNK + PLACE + MOVE
                + perf_dump.marker("typing") + IMAGE + PLACE + MOVE
                + perf_dump.marker("scroll") + PLACE + MOVE)

    def test_each_actions_bytes_are_averaged_over_its_cycles(self):
        found = perf_dump.by_action(self.dump())
        self.assertEqual(set(found), {"typing", "scroll"})
        self.assertEqual(found["typing"]["cycles"], 2)
        first = len(IMAGE) + 2 * len(CHUNK) + len(PLACE) + len(MOVE)
        second = len(IMAGE) + len(PLACE) + len(MOVE)
        self.assertEqual(found["typing"]["bytes"], (first + second) // 2)
        self.assertEqual(found["scroll"]["bytes"], len(PLACE) + len(MOVE))

    def test_sequences_are_counted_by_kind_and_what_comes_before_a_marker_is_left_out(self):
        typing = perf_dump.by_action(self.dump())["typing"]["kinds"]
        self.assertEqual(typing[b"_Gm=1,"][0], 1)
        self.assertEqual(typing[b"_Ga=t,"][0], 1)
        self.assertEqual(typing[b"_Ga=p,"][0], 1)
        self.assertEqual(typing[b"[N;NH"][0], 1)
        self.assertNotIn(b"before", b"".join(typing))

    def test_image_sizes_tell_a_taller_row_from_a_wider_one(self):
        data = IMAGE + IMAGE + IMAGE.replace(b"s=1275,v=50", b"s=1235,v=57")
        self.assertEqual(perf_dump.image_sizes(data),
                         {(1275, 50): 2, (1235, 57): 1})

    def test_a_dump_file_is_named_for_the_directory_of_its_binary(self):
        with tempfile.TemporaryDirectory() as directory:
            with perf_dump.dump_file(directory, "/x/release/cellix") as f:
                f.write(b"a")
            names = [p.name for p in Path(directory).iterdir()]
        self.assertEqual(len(names), 1)
        self.assertTrue(names[0].startswith("release-") and names[0].endswith(".bin"), names)


if __name__ == "__main__":
    unittest.main()
