from unittest import TestCase

from persistence_report import accounting


class WorkAudit(TestCase):
    def setUp(self):
        self.work = dict(regional_expansions=5, procedure_local_compilations=3,
                         binding_lowering_hits=2, binding_same_input=3, binding_covered=2,
                         procedure_binding_invalidations=4, regional_blocks=15,
                         binding_block_selections=8, binding_shared_blocks=3,
                         binding_patched_blocks=4, persistent_retention_requests=10,
                         persistent_retention_hits=8, persistent_rewrite_requests=12,
                         persistent_rewrite_hits=9)

    def test_work_reservations_survive_reuse(self):
        accounting('All', self.work)
        for key in ('regional_expansions', 'binding_lowering_hits', 'binding_covered',
                    'binding_same_input', 'procedure_local_compilations', 'regional_blocks',
                    'binding_block_selections', 'binding_shared_blocks', 'binding_patched_blocks',
                    'persistent_rewrite_requests', 'persistent_retention_requests'):
            with self.subTest(key=key), self.assertRaises(ValueError):
                accounting('All', {**self.work, key: 0})

    def test_shadow_must_run_every_reference(self):
        with self.assertRaises(ValueError):
            accounting('Shadow', self.work)
        fresh = dict(self.work, binding_block_selections=15, binding_lowering_hits=0,
                     procedure_local_compilations=5, binding_identical_lowering=3)
        accounting('Shadow', fresh)
        with self.assertRaises(ValueError):
            accounting('Shadow', dict(fresh, binding_identical_lowering=1))


class PayloadAudit(TestCase):
    def test_overlap_with_later_reuse_of_address(self):
        from retention import reconcile
        counts, peak, size = reconcile([
            'held Retention a', 'held Loads b', 'hit Loads a',
            'released b 80', 'held Copies b', 'released a 50', 'released b 15',
        ])
        self.assertEqual((peak, size), (2, 130))
        self.assertEqual(counts['Loads', 'hit'], 1)
        with self.assertRaises(ValueError):
            reconcile(['held Copies a'])
        with self.assertRaises(ValueError):
            reconcile(['held Copies a', 'released a 5', 'hit Copies a'])
