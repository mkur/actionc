from unittest import TestCase

from measure_validation import repeat_pair
from validation_report import reconcile


class ValidationAudit(TestCase):
    def test_matrix_rechecks_consistent_small_slowdowns(self):
        baseline = [1.0, 1.0, 1.0]
        self.assertTrue(repeat_pair(baseline, [1.01] * 3, True))
        self.assertFalse(repeat_pair(baseline, [1.01] * 3, False))
        self.assertFalse(repeat_pair(baseline, [1.01, 0.99, 1.01], True))
        self.assertTrue(repeat_pair(baseline, [1.0, 1.0, 1.07], False))

    def test_application_counts_and_order(self):
        names = ['PointerBytePlusOne', 'SArgs']
        rows = [dict(probe='Hit', family=names[0], valid=True),
                dict(probe='Unqualified', family=names[1], valid=False)]
        work = dict(rewrite_validation_checks=2, rewrite_validation_hits=1,
                    rewrite_validation_fresh=1, late_cleanup_preservation_replays=1)
        self.assertEqual(reconcile(rows, names, work), 1)
        for key in work:
            with self.assertRaises(ValueError):
                reconcile(rows, names, {**work, key: 0})
        with self.assertRaises(ValueError):
            reconcile(rows[::-1], names, work)
        for bad in [dict(valid=False), dict(family='PointerRetention')]:
            changed = [dict(rows[0], **bad), rows[1]]
            with self.assertRaises(ValueError):
                reconcile(changed, [r['family'] for r in changed], work)
