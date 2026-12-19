"""report: shows a file of expenses.

    python3 -m report.cli expenses.tsv [--category NAME]
"""
import argparse
import sys

from report.model import load
from report.render import table


def main(argv=None, out=sys.stdout):
    parser = argparse.ArgumentParser(prog="report")
    parser.add_argument("file")
    parser.add_argument("--category")
    args = parser.parse_args(argv)
    expenses = load(args.file)
    if args.category:
        expenses = [e for e in expenses if e.category == args.category]
    out.write(table(expenses))
    return 0


if __name__ == "__main__":
    sys.exit(main())
