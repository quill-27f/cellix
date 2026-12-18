import os
import subprocess
import sys
import tempfile
import unittest

from ledger import dates

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def cli(*args, ledger):
    env = dict(os.environ, LEDGER=ledger, PYTHONPATH=ROOT)
    return subprocess.run([sys.executable, "-m", "ledger.cli", *args], env=env,
                          capture_output=True, text=True)


class Ledger(unittest.TestCase):
    def test_add_list_total(self):
        with tempfile.TemporaryDirectory() as d:
            ledger = os.path.join(d, "ledger.json")
            self.assertEqual(cli("add", "2026-12-01", "Rent", "-950.00", ledger=ledger).returncode, 0)
            self.assertEqual(cli("add", "2026-12-02", "Refund", "0.10", ledger=ledger).returncode, 0)
            self.assertIn("Rent", cli("list", ledger=ledger).stdout)
            self.assertEqual(cli("total", ledger=ledger).stdout.strip(), "-949.90")

    def test_bank_dates(self):
        self.assertEqual(dates.from_bank("25/12/2026"), "2026-12-25")


if __name__ == "__main__":
    unittest.main()
