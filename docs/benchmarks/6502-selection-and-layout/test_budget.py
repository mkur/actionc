import unittest

from budget import BYTES, FIXED, LOCAL, observe


class Observer(unittest.TestCase):
    def setUp(self):
        self.events = []
        self.ledger = []
        self.work(0, 'core', 'core_entry_baseline')

    def add(self, attempt, kind, **data):
        index = len(self.events)
        self.events.append((dict(id=index, attempt=attempt, kind=kind, data=data), 'test'))
        return index

    def start(self, attempt, stage, purpose='pipeline-attempt', parent=0):
        self.add(attempt, 'attempt-start', stage=stage, purpose=purpose, parent=parent)

    def work(self, attempt, kind, reason, status='completed'):
        index = self.add(attempt, 'core-entry' if kind == 'core' else 'work', reason=reason)
        self.ledger.append(dict(event=index, kind=kind, reason=reason, status=status))
        return index

    def observe(self):
        return observe(self.events, self.ledger)

    def test_reference_requests_and_reuse(self):
        self.start(1, 'record_bases')
        self.work(1, 'selector', 'physical-map')
        self.work(1, 'selector', 'cost', 'hit')
        self.work(1, 'reuse', 'winner_cost_reuses')
        self.work(0, 'direct', 'final-artifact')
        result = self.observe()
        self.assertIsNone(result.slot)
        self.assertEqual([r['category'] for r in result.requests], [FIXED, FIXED, LOCAL, BYTES])

    def test_late_candidate_and_replay_share_one_charge(self):
        self.start(1, 'argument_staging/x_forwarding')
        self.work(1, 'selector', 'physical-map', 'hit')
        self.work(1, 'selector', 'cost', 'hit')
        slot = self.work(1, 'selector', 'cost')
        self.work(1, 'selector', 'physical-map', 'hit')
        self.add(1, 'selection', outcome='accepted')
        result = self.observe()
        self.assertEqual(slot, result.slot)
        self.assertIsNone(result.first_denial)
        self.assertEqual(result.requests[2]['observed'], 'accepted')

    def test_rejected_layout_still_blocks_later_placement(self):
        self.start(1, 'branch-sharing', 'grouped-finalization')
        self.work(1, 'direct', 'final-artifact')
        self.add(1, 'branch-sharing-group', outcome='rejected')
        self.start(2, 'cross-call-homes', 'batch-trial')
        self.start(3, 'core-materialization', parent=2)
        self.work(3, 'core', 'core_entry_placement')
        self.add(2, 'cross-call-home-result', accepted=True)
        result = self.observe()
        self.assertEqual([r['action'] for r in result.requests], ['admit', 'observe', 'deny'])
        self.assertEqual([r['inputs_uncertain'] for r in result.decisions], [False, True])

    def test_outer_control_does_not_reserve_and_callbacks_do_not_reset(self):
        self.add(0, 'work-begin', name='aggregate_control_core_runs')
        self.start(1, 'inlining')
        self.add(1, 'inline-expansion', caller=7, callee=3, sites=2)
        self.add(1, 'work-begin', name='inline_candidate_materializations')
        self.work(1, 'core', 'core_entry_inline')
        self.add(1, 'work-end', name='inline_candidate_materializations')
        self.add(1, 'inline-selection', outcome='rejected')
        self.add(0, 'work-end', name='aggregate_control_core_runs')
        self.add(0, 'work-begin', name='aggregate_proposal_core_runs')
        self.work(0, 'core', 'core_entry_baseline')
        self.add(0, 'work-begin', name='widened-byte-products')
        self.work(0, 'core', 'core_entry_product')
        self.add(0, 'work-end', name='widened-byte-products')
        self.add(0, 'selection', stage='widened-byte-products', outcome='accepted')
        self.add(0, 'work-end', name='aggregate_proposal_core_runs')
        self.add(0, 'direct-aggregate-result', reason='growth')
        result = self.observe()
        self.assertEqual([r['action'] for r in result.requests], ['admit', 'deny', 'deny'])
        self.assertEqual([r['observed'] for r in result.requests], ['rejected', 'rejected', 'accepted'])
        self.assertEqual(result.requests[0]['group']['sites'], 2)

    def test_unknown_measurement_is_not_free(self):
        self.start(1, 'another-selector')
        self.work(1, 'selector', 'cost')
        with self.assertRaises(ValueError):
            self.observe()


if __name__ == '__main__':
    unittest.main()
