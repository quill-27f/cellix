import os
import tempfile
import unittest

from notes import sync
from notes.server import Server
from notes.store import Store


class Replica(Server):
    """A replica that hands changes out as the real server may: newest first, and once more."""

    def deliver(self, changes):
        changes = sorted(changes, key=lambda n: n.rev, reverse=True)
        return changes + changes


class Counting(Server):
    def __init__(self):
        super().__init__()
        self.puts = 0

    def put(self, id, base_rev, text):
        self.puts += 1
        return super().put(id, base_rev, text)


class Hidden(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = os.path.join(self.dir.name, "notes.json")

    def tearDown(self):
        self.dir.cleanup()

    def test_edits_here_reach_the_server_and_come_back_at_its_revision(self):
        server, store = Server(), Store(self.path)
        store.edit("a", "mine")
        sync.run(store, server)
        self.assertEqual(server.notes["a"].text, "mine")
        self.assertEqual((store.get("a").rev, store.get("a").text), (server.notes["a"].rev, "mine"))

    def test_late_and_repeated_changes_never_replace_a_newer_one(self):
        server, store = Replica(), Store(self.path)
        server.edit_elsewhere("a", "first")
        server.edit_elsewhere("a", "second")
        server.edit_elsewhere("a", "third")
        sync.run(store, server)
        self.assertEqual(store.get("a").text, "third")
        self.assertEqual(store.get("a").rev, 3)

    def test_a_conflicting_edit_here_is_kept(self):
        server, store = Server(), Store(self.path)
        server.edit_elsewhere("a", "base")
        sync.run(store, server)
        store.edit("a", "ours")
        server.edit_elsewhere("a", "theirs")
        sync.run(store, server)
        self.assertEqual(store.get("a").text, "theirs")
        texts = [n.text for n in store.all()]
        self.assertIn("ours", texts)
        on_server = [n.text for n in server.notes.values()]
        self.assertIn("theirs", on_server)

    def test_an_edit_is_sent_once(self):
        server, store = Counting(), Store(self.path)
        store.edit("a", "mine")
        sync.run(store, server)
        sent = server.puts
        sync.run(store, server)
        self.assertEqual(server.puts, sent)

    def test_a_store_reopened_still_knows_what_to_send(self):
        server = Server()
        store = Store(self.path)
        store.edit("a", "made before a restart")
        sync.run(Store(self.path), server)
        self.assertEqual(server.notes["a"].text, "made before a restart")


if __name__ == "__main__":
    unittest.main()
