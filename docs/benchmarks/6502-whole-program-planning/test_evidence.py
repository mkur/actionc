import json
from pathlib import Path
import tempfile
import unittest

from evidence import journal
from timing import repeat


class Accounting(unittest.TestCase):
    def test_reverse_timing_order(self):
        self.assertFalse(repeat([1, 1, 1], [.90, .92, .91]))
        self.assertTrue(repeat([1, 1, 1.06], [.90, .92, .91]))
        self.assertTrue(repeat([1, 1, 1], [1.03, 1.04, 1.03]))

    def test_admissions_match_choices(self):
        events = [dict(kind='comparison-request', data=dict(edit='Cleanup', sites=[13])),
                  dict(kind='comparison-choice', data=dict(edit='Cleanup')),
                  dict(kind='proposal', data=dict(edit='Cleanup', outcome='reserved'))]
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            (folder/'trace').mkdir()
            path = folder/'trace/events.jsonl'
            for ending in ('\n', '\r\n'):
                def write(items):
                    path.write_bytes(ending.join(map(json.dumps, items)).encode())
                write(events)
                self.assertEqual(journal(folder), ([events[0]['data']], 'Cleanup', 'Cleanup'))
                write(events + [events[-1]])
                with self.assertRaises(ValueError):
                    journal(folder)
                write(events[:2] + [dict(kind='proposal', data=dict(edit='Placement', outcome='reserved'))])
                with self.assertRaises(ValueError):
                    journal(folder)


if __name__ == '__main__':
    unittest.main()
