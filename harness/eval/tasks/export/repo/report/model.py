"""Expense records."""
from dataclasses import dataclass


@dataclass
class Expense:
    date: str
    payee: str
    amount_cents: int
    category: str


def load(path):
    """Reads expenses from a tab-separated file: date, payee, amount in cents, category."""
    expenses = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            date, payee, cents, category = line.split("\t")
            expenses.append(Expense(date, payee, int(cents), category))
    return expenses
