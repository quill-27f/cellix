"""A stand-in for the notes server, in memory, behaving as the real one does.

The server numbers every change it accepts with a sequence number. `changes_since(n)` gives
the notes changed after change n, with the newest sequence number, so a client can ask again
from there. Like the real server, it delivers each change at least once and in no particular
order: a change can come again, or after a newer one, when a request is retried or served by
another replica.
"""
from notes.model import Note


class Conflict(Exception):
    """The note has a newer revision on the server than the one the edit was based on."""

    def __init__(self, current):
        super().__init__(f"{current.id} is at revision {current.rev} on the server")
        self.current = current


class Server:
    def __init__(self):
        self.notes = {}
        self.log = []  # (sequence number, Note) for every change accepted

    def changes_since(self, seq):
        changes = [note for n, note in self.log if n > seq]
        return self.deliver(changes), len(self.log)

    def deliver(self, changes):
        """How this replica hands changes out: in order, here. Others differ."""
        return list(changes)

    def put(self, id, base_rev, text):
        """Accepts an edit made on revision `base_rev` of a note; returns the new revision.
        Raises Conflict when the server has a newer revision than that."""
        current = self.notes.get(id)
        current_rev = current.rev if current else 0
        if base_rev != current_rev:
            raise Conflict(current)
        note = Note(id, current_rev + 1, text)
        self.notes[id] = note
        self.log.append((len(self.log) + 1, note))
        return note.rev

    def edit_elsewhere(self, id, text):
        """Another client's edit, accepted on top of the newest revision."""
        current = self.notes.get(id)
        return self.put(id, current.rev if current else 0, text)
