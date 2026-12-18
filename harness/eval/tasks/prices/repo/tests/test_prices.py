import csv
import os
import unittest

from shop.prices import PRICES

DATA = os.path.join(os.path.dirname(__file__), "..", "data", "prices-2026.csv")


class PricesTest(unittest.TestCase):
    def test_prices_match_the_2026_export(self):
        with open(DATA, encoding="utf-8") as f:
            export = {row["code"]: int(row["cents"]) for row in csv.DictReader(f)}
        self.assertEqual(PRICES, export)


if __name__ == "__main__":
    unittest.main()
