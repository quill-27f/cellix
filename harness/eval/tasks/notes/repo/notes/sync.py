"""Syncing the notes here with the server."""


def pull(store, server):
    """Takes the server's changes since the last sync."""
    changes, cursor = server.changes_since(store.cursor)
    for note in changes:
        store.merge(note)
    store.cursor = cursor
    store.save()
