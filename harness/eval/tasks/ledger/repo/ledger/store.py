"""The ledger's entries, kept as JSON: each a date (YYYY-MM-DD), a payee and an amount."""
import json
import os
from decimal import Decimal


def path():
    return os.environ.get("LEDGER", "ledger.json")


def load():
    if not os.path.exists(path()):
        return []
    with open(path(), encoding="utf-8") as f:
        return [dict(e, amount=Decimal(e["amount"])) for e in json.load(f)]


def save(entries):
    with open(path(), "w", encoding="utf-8") as f:
        json.dump([dict(e, amount=str(e["amount"])) for e in entries], f, indent=1)


def total(entries):
    return sum((e["amount"] for e in entries), Decimal("0"))
