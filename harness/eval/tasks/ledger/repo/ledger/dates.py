"""Dates as the ledger keeps them, YYYY-MM-DD."""
from datetime import datetime


def iso(text):
    """A date the person typed, YYYY-MM-DD, checked."""
    return datetime.strptime(text, "%Y-%m-%d").strftime("%Y-%m-%d")


def from_bank(text):
    """A date as the bank's export writes it, day first (DD/MM/YYYY), as YYYY-MM-DD."""
    for shape in ("%m/%d/%Y", "%d/%m/%Y"):
        try:
            return datetime.strptime(text.strip(), shape).strftime("%Y-%m-%d")
        except ValueError:
            continue
    raise ValueError(f"not a date: {text!r}")
