"""Small checks for capture provenance, line endings and the timing gate."""
import json
from pathlib import Path
import tempfile
import unittest

import report


class StudyTests(unittest.TestCase):
    def test_missing_and_changed_capture(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            with self.assertRaises(FileNotFoundError):
                report.controls(root)
            case = root / 'Forecast/O2' / report.CASES[0]
            case.mkdir(parents=True)
            (case / 'xex').write_bytes(b'\xff\xff\r\n')
            with self.assertRaisesRegex(ValueError, 'changed control'):
                report.controls(root)

    def test_order_count_path_and_noise(self):
        hashes = dict.fromkeys(report.CASES, 'ok')
        rows = []
        for case in report.CASES:
            for batch in range(2):
                for i in range(1, 4):
                    arms = ['estimated', 'late', 'early', 'repeat']
                    if (batch+i) % 2:
                        arms.reverse()
                    for arm in arms:
                        wall = {'estimated': 150, 'late': 120, 'early': 110, 'repeat': 125+batch*5}[arm]
                        rows.append(dict(name=case, arm=arm, batch=batch, round=i,
                                         hash='ok', entries=[[int(arm != 'early')]*3, [1]*3],
                                         whole=[wall, wall], interval=[20, 20], alloc=[0, 0],
                                         check=[1, 1], capture=[2, 2], work={}))

        def parse(items, newline='\n'):
            log = newline.join(['PLACEMENT '+json.dumps(r) for r in items] +
                               ['test result: ok. 1 passed'])
            return report.parse(log, 'time', hashes)

        self.assertEqual(parse(rows), parse(rows, '\r\n'))
        self.assertEqual([r['passes'] for r in report.timings(rows)[2]], [True, False]*2)
        with self.assertRaisesRegex(ValueError, 'sample count'):
            parse(rows[:-1])
        with self.assertRaisesRegex(ValueError, 'wrong image'):
            parse([dict(rows[0], hash='bad'), *rows[1:]])
        with self.assertRaisesRegex(ValueError, 'wrong image or path'):
            parse([dict(rows[0], entries=[[0]*3]*2), *rows[1:]])


if __name__ == '__main__':
    unittest.main()
