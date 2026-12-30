import unittest

from calibrate import classify


class Calibration(unittest.TestCase):
    def test_not_a_guarantee(self):
        for predicted, actual, verdict in [
            (1, 0, 'false win'),
            (0, 1, 'missed win'),
            (5, 2, 'error'),
            (0, 0, 'exact'),
            (3, None, 'unpriced'),
        ]:
            self.assertEqual(classify({'bytes': predicted, 'unknown': 0}, actual), verdict)
            self.assertEqual(classify({'bytes': predicted, 'unknown': 1}, actual), 'unpriced')
