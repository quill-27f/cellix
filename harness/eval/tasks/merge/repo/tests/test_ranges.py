import unittest

from bookings.ranges import merge, total_days


class MergeTest(unittest.TestCase):
    def test_overlapping(self):
        self.assertEqual(merge([(1, 5), (3, 8)]), [(1, 8)])

    def test_apart(self):
        self.assertEqual(merge([(1, 3), (5, 8)]), [(1, 3), (5, 8)])

    def test_empty(self):
        self.assertEqual(merge([]), [])

    def test_total(self):
        self.assertEqual(total_days([(1, 5), (3, 8)]), 7)


if __name__ == "__main__":
    unittest.main()
