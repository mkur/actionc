from unittest import TestCase

from callee_report import reconcile, work_rows
from publish import batches


class Audit(TestCase):
    def test_accounting(self):
        data = dict(requests=6, builds=2, updates=3, visits=10,
                    body=3, dependency=2, equal=4, rebuilds={'recursive': 1})
        result = reconcile(data)
        self.assertEqual((result['hits'], result['rebuilds']), (1, 1))
        for bad in [dict(requests=4), dict(visits=2), dict(equal=6),
                    dict(rebuilds={'coverage': 3}), dict(rebuilds={'other': 1})]:
            with self.assertRaises(ValueError):
                reconcile({**data, **bad})

    def test_diagnostics_are_visible_and_excluded_from_totals(self):
        rows = [dict(phase=phase, policy='rewrite', path='request', file='mir6502/test.rs',
                     line=1, work=dict(requests=1, builds=1, visits=2))
                for phase in ('winner', 'diagnostic')]
        counts = dict(callee_analysis_requests=1, callee_analysis_builds=1,
                      callee_analysis_visits=2)
        self.assertEqual(len(list(work_rows({}, rows, counts, False))), 2)
        counts['callee_analysis_visits'] = 4
        with self.assertRaises(ValueError):
            list(work_rows({}, rows, counts, False))

    def test_paired_rounds_reject_missing_duplicate_or_partial_reverse(self):
        pair = ('SFresh', 'SDelta')
        runs = [dict(build=label, reverse='0', round=str(n), wall_s='1', rss_kib='500')
                for n in range(1, 4) for label in pair]
        self.assertEqual(batches(runs, pair)[0]['samples'], 3)
        for incomplete in (runs[:-1], runs + runs[:1], runs + [dict(runs[0], reverse='1')]):
            with self.assertRaises(ValueError):
                batches(incomplete, pair)
