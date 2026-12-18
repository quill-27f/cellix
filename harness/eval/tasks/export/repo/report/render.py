"""Renders expenses for people to read."""


def money(cents):
    sign = "-" if cents < 0 else ""
    cents = abs(cents)
    return f"{sign}{cents // 100}.{cents % 100:02d}"


def table(expenses):
    rows = [("Date", "Payee", "Amount", "Category")]
    rows += [(e.date, e.payee, money(e.amount_cents), e.category) for e in expenses]
    widths = [max(len(r[i]) for r in rows) for i in range(4)]
    lines = []
    for row in rows:
        lines.append("  ".join(cell.ljust(w) for cell, w in zip(row, widths)).rstrip())
    return "\n".join(lines) + "\n"
