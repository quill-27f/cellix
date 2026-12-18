"""The notes kept here, in a JSON file, and where the last sync got to."""
import json
import os

from notes.model import Note


class Store:
    def __init__(self, path="notes.json"):
        self.path = path
        self.notes = {}
        self.cursor = 0
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                data = json.load(f)
            self.notes = {n["id"]: Note(**n) for n in data["notes"]}
            self.cursor = data["cursor"]

    def save(self):
        data = {"notes": [vars(n) for n in self.notes.values()], "cursor": self.cursor}
        with open(self.path, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=1)

    def get(self, id):
        return self.notes.get(id)

    def all(self):
        return list(self.notes.values())

    def edit(self, id, text):
        """Changes a note here, or makes it: its revision goes up by one."""
        note = self.notes.get(id)
        rev = note.rev + 1 if note else 1
        self.notes[id] = Note(id, rev, text)
        self.save()
        return self.notes[id]

    def merge(self, note):
        """Takes a note from the server: its revision replaces ours."""
        mine = self.notes.get(note.id)
        if mine is None or note.rev != mine.rev:
            self.notes[note.id] = Note(note.id, note.rev, note.text)
        self.save()
