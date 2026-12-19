import io
import os
import unittest

from report.cli import main

SAMPLE = os.path.join(os.path.dirname(__file__), "..", "sample.tsv")


class CliTest(unittest.TestCase):
    def test_table(self):
        out = io.StringIO()
        main([SAMPLE], out)
        self.assertIn("Corner Cafe", out.getvalue())
        self.assertIn("-8.99", out.getvalue())

    def test_category(self):
        out = io.StringIO()
        main([SAMPLE, "--category", "food"], out)
        self.assertNotIn("Rail", out.getvalue())


if __name__ == "__main__":
    unittest.main()
