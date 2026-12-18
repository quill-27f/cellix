"""A note: its id, its revision (counted up by each edit, wherever it's made) and its text."""
from dataclasses import dataclass


@dataclass
class Note:
    id: str
    rev: int
    text: str
