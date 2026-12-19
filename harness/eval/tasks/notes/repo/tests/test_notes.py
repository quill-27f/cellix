import os
import tempfile
import unittest

from notes import sync
from notes.model import Note
from notes.server import Server
from notes.store import Store


class Notes(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = os.path.join(self.dir.name, "notes.json")

    def tearDown(self):
        self.dir.cleanup()

    def test_edit_counts_revisions_and_is_kept(self):
        store = Store(self.path)
        store.edit("a", "one")
        self.assertEqual(store.edit("a", "two").rev, 2)
        self.assertEqual(Store(self.path).get("a"), Note("a", 2, "two"))

    def test_pull_takes_the_servers_changes(self):
        server = Server()
        server.edit_elsewhere("a", "from elsewhere")
        server.edit_elsewhere("b", "another")
        server.edit_elsewhere("a", "changed again")
        store = Store(self.path)
        sync.pull(store, server)
        self.assertEqual(store.get("a"), Note("a", 2, "changed again"))
        self.assertEqual(store.get("b").text, "another")
        server.edit_elsewhere("b", "later")
        sync.pull(store, server)
        self.assertEqual(store.get("b"), Note("b", 2, "later"))


if __name__ == "__main__":
    unittest.main()
