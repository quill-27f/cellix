import csv
import io
import os
import unittest

from report.cli import main

SAMPLE = os.path.join(os.getcwd(), "sample.tsv")


def run(*args):
    out = io.StringIO()
    main([SAMPLE, *args], out)
    return out.getvalue()


class Hidden(unittest.TestCase):
    def test_csv_rows(self):
        rows = list(csv.reader(io.StringIO(run("--format", "csv"))))
        self.assertEqual(rows[0], ["date", "payee", "amount", "category"])
        self.assertEqual(rows[1], ["2026-11-02", "Corner Cafe", "12.50", "food"])
        self.assertEqual(rows[2], ["2026-11-03", "Rail, Ltd", "43.00", "travel"])
        self.assertEqual(rows[3], ["2026-11-05", 'Book "Shop"', "-8.99", "refund"])
        self.assertEqual(len(rows), 4)

    def test_csv_with_category(self):
        rows = list(csv.reader(io.StringIO(run("--format", "csv", "--category", "travel"))))
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[1][1], "Rail, Ltd")

    def test_table_is_default(self):
        self.assertEqual(run(), run("--format", "table"))
        self.assertIn("Corner Cafe", run())


if __name__ == "__main__":
    unittest.main()
