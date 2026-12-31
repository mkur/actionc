from copy import deepcopy
from pathlib import Path
import json
import tempfile
import unittest

from compare import compare, dump, summarize


class Comparison(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name)
        (self.out/'trace').mkdir()
        for name in ('xex', 'listing', 'output', 'diagnostics', 'trace.log'):
            (self.out/name).write_bytes(b'abc')
        dump(self.out/'input.json', {'inputs': 'control'})
        self.m = dict(status='complete', first_omitted_stage=None, filter_errors=[],
                      final_layout=3, final_snapshot=2, work=dict(emission_invocations=0))
        self.rows = [('goal-comparison', dict(selector='inline', committed_charge=4)),
                     ('selection', dict(stage='inline', outcome='accepted')),
                     ('snapshot', dict(program_identity='specific program')),
                     ('final-layout', dict(snapshot=2)),
                     ('final-artifact-selection', dict(snapshot=2))]
        self.left = self.write()

    def write(self, newline='\n', attempt=1):
        dump(self.out/'trace/manifest.json', self.m)
        with (self.out/'trace/events.jsonl').open('w', newline=newline) as f:
            for i, (k, d) in enumerate(self.rows):
                print(json.dumps(dict(id=i, kind=k, data=d, attempt=attempt)), file=f)
        return summarize(self.out)

    def errors(self, right, mode='measurement'):
        return compare(self.left, right, mode)['errors']

    def test_artifacts(self):
        for name in self.left['hashes']:
            path = self.out/name
            path.write_bytes(b'abx')
            self.assertEqual(self.errors(self.write()), [name])
            path.write_bytes(b'abc')

    def test_missing_and_cost(self):
        self.rows[0][1]['committed_charge'] = 5
        other = self.write()
        self.assertEqual(self.errors(other), ['decisions'])
        self.assertEqual(compare(self.left, other, 'measurement')['first']['index'], 0)
        self.rows[0] = ('attempt-end', {})
        self.assertEqual(self.errors(self.write(), 'strict'), ['decisions'])

    def test_work_and_ids(self):
        self.assertFalse(self.errors(self.write('\r\n', attempt=5), 'strict'))
        self.m['work']['extra'] = 1
        self.assertFalse(self.errors(self.write()))
        self.assertEqual(self.errors(self.write(), 'strict'), ['work'])
        self.m['status'] = 'truncated'
        with self.assertRaises(ValueError):
            self.write()

    def test_first_plan_item_and_input_mismatch(self):
        other = deepcopy(self.left)
        self.left['plan'] = [{'form': 'short'}, {'form': 'long'}]
        other['plan'] = [{'form': 'short'}]
        report = compare(self.left, other, 'measurement')
        self.assertEqual(report['first_plan_item']['index'], 1)
        self.assertEqual(self.errors(other, 'strict'), ['plan'])
        other['inputs'] = {'inputs': 'changed'}
        self.assertEqual(self.errors(other), ['inputs'])

    def test_policy_requires_evidence(self):
        other = deepcopy(self.left)
        other['decisions'].pop(0)
        other['hashes']['xex'] = 'new'
        self.assertTrue(self.errors(other, 'policy'))
        for obj in (self.left, other):
            obj['policy'] = dict(xex=obj['hashes']['xex'], abi='same', behavior='same',
                                 cycles=[80], occupied_end=4000, proofs_passed=True)
        self.assertFalse(self.errors(other, 'policy'))
        other['policy']['abi'] = 'changed'
        self.assertEqual(self.errors(other, 'policy'), ['abi'])


if __name__ == '__main__':
    unittest.main()
