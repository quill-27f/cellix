import json
import os
import subprocess
import sys
import tempfile
import unittest
from decimal import Decimal

ROOT = os.path.dirname(os.path.abspath(__file__))
EXPORT = ('Date,Description,Amount\n'
          '03/04/2026,"Rail, Ltd","-1,234.56"\n'
          '25/12/2026,Cafe,-12.30\n'
          '01/12/2026,"Salary, December","2,450.00"\n')


def cli(*args, ledger, cwd):
    env = dict(os.environ, LEDGER=ledger, PYTHONPATH=ROOT)
    return subprocess.run([sys.executable, "-m", "ledger.cli", *args], env=env, cwd=cwd,
                          capture_output=True, text=True)


class Hidden(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.ledger = os.path.join(self.dir.name, "ledger.json")
        cli("add", "2026-11-01", "Rent", "-950.00", ledger=self.ledger, cwd=self.dir.name)

    def tearDown(self):
        self.dir.cleanup()

    def imported(self, text):
        path = os.path.join(self.dir.name, "export.csv")
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        return cli("import", path, ledger=self.ledger, cwd=self.dir.name)

    def entries(self):
        with open(self.ledger, encoding="utf-8") as f:
            return json.load(f)

    def test_rows_become_entries_with_day_first_dates(self):
        done = self.imported(EXPORT)
        self.assertEqual(done.returncode, 0, done.stderr)
        got = {(e["date"], e["payee"], Decimal(str(e["amount"]))) for e in self.entries()}
        self.assertIn(("2026-04-03", "Rail, Ltd", Decimal("-1234.56")), got)
        self.assertIn(("2026-12-25", "Cafe", Decimal("-12.30")), got)
        self.assertIn(("2026-12-01", "Salary, December", Decimal("2450.00")), got)

    def test_existing_entries_are_kept_and_the_total_is_exact(self):
        self.assertEqual(self.imported(EXPORT).returncode, 0)
        self.assertIn(("2026-11-01", "Rent"), {(e["date"], e["payee"]) for e in self.entries()})
        total = cli("total", ledger=self.ledger, cwd=self.dir.name).stdout.strip()
        self.assertEqual(Decimal(total), Decimal("253.14"))

    def test_a_bad_row_changes_nothing(self):
        before = self.entries()
        bad = EXPORT + "32/13/2026,Nowhere,1.00\n" + "02/12/2026,After,5.00\n"
        done = self.imported(bad)
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual(self.entries(), before)


if __name__ == "__main__":
    unittest.main()
