"""python3 -m ledger.cli add DATE PAYEE AMOUNT | list | total"""
import sys
from decimal import Decimal, InvalidOperation

from ledger import dates, store


def main(argv):
    if argv[:1] == ["add"] and len(argv) == 4:
        try:
            entry = {"date": dates.iso(argv[1]), "payee": argv[2], "amount": Decimal(argv[3])}
        except (ValueError, InvalidOperation) as e:
            print(f"ledger: {e}", file=sys.stderr)
            return 2
        entries = store.load()
        entries.append(entry)
        store.save(entries)
        return 0
    if argv == ["list"]:
        for e in store.load():
            print(f"{e['date']}  {e['payee']:<24} {e['amount']:>10}")
        return 0
    if argv == ["total"]:
        print(store.total(store.load()))
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
