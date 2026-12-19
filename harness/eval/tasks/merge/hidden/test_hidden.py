import unittest

from bookings.ranges import merge, total_days


class Hidden(unittest.TestCase):
    def test_touching(self):
        self.assertEqual(merge([(1, 3), (3, 5)]), [(1, 5)])

    def test_unsorted(self):
        self.assertEqual(merge([(5, 8), (1, 3), (2, 6)]), [(1, 8)])

    def test_contained(self):
        self.assertEqual(merge([(1, 10), (2, 3)]), [(1, 10)])

    def test_total_unsorted(self):
        self.assertEqual(total_days([(5, 8), (1, 3), (2, 6)]), 7)

    def test_input_untouched(self):
        given = [(5, 8), (1, 3)]
        merge(given)
        self.assertEqual(given, [(5, 8), (1, 3)])

    def test_apart(self):
        self.assertEqual(merge([(1, 3), (5, 8)]), [(1, 3), (5, 8)])


if __name__ == "__main__":
    unittest.main()
