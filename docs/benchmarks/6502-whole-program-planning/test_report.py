import tempfile
import unittest
from pathlib import Path

from report import check_work, compare_pair, manifest, runtime


class Evidence(unittest.TestCase):
    def test_control(self):
        check_work(dict(plan_form_passes=1, plan_layout_solves=1,
                        materializations=1, byte_encodings=1), True)
        with self.assertRaises(ValueError):
            compare_pair(dict(inputs=['a']), dict(inputs=['b']), 'policy')

    def test_second_solve_requires_an_admission(self):
        work = dict(plan_form_passes=2, plan_layout_solves=2,
                    materializations=1, byte_encodings=2)
        check_work(dict(work, budget_admissions=1), True)
        for edits in ({}, {'budget_admissions': 2},
                      {'budget_admissions': 1, 'sizing_walks': 1}):
            with self.assertRaises(ValueError):
                check_work(dict(work, **edits), True)

    def test_missing_and_failed(self):
        with tempfile.TemporaryDirectory() as name:
            path = Path(name)
            self.assertEqual(runtime(path, 'robot-full')[0], 'missing')
            for newline in ('\n', '\r\n'):
                (path/'vm.log').write_bytes(newline.join([
                    'actors=false xex=12 play=4 draw=5 peak=6',
                    'test result: FAILED']).encode())
                state, cycles, *_ = runtime(path, 'robot-standalone')
                self.assertEqual((state, cycles.get('empty_draw')), ('fail', 5))
                self.assertNotIn('four_draw', cycles)
            (path/'trace').mkdir()
            (path/'trace/manifest.json').write_text('{"status":"truncated"}')
            with self.assertRaises(ValueError):
                manifest(path)


if __name__ == '__main__':
    unittest.main()
