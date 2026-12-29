"""Observe the shared slot in current standalone journals. Never run a selector."""
import argparse
from collections import Counter
from pathlib import Path

from work import STRUCTURAL, audit, dump, jobs, journal, matrix

LOCAL = 'local-evidence'
FIXED = 'fixed-program-layout'
BYTES = 'required-bytes'
COMPETE = 'competing-program'

# These requests price a program already charged at core entry.
PRE_HOME = {'loop_motion', 'comparison_loops', 'call_predicates', 'address_values',
            'copy_values', 'scalar_captures', 'captured_comparisons'}
# Each selector first measures its immutable original. That evidence stays
# live through the trial, including when a later replay needs another view.
LATE = {'record_bases', 'register_copies', 'pointer_retention', 'pointer-promotion',
        'argument_staging', 'pointer_byte_plus_one', 'pointer_load_sharing',
        'argument_staging/x_forwarding', 'word_load_sharing', 'constant-selection',
        'row-address', 'sargs', 'pointer_retention/checked_ranges'}
OUTER = {'aggregate_proposal_core_runs', 'widened-byte-products',
         'constant-byte-products', 'inline-byte-products', 'inline_candidate_materializations'}


class Budget:
    def __init__(self):
        self.slot = None
        self.first_denial = None
        self.requests = []
        self.decisions = []

    def request(self, event, caller, reason, category, **details):
        action = 'observe'
        if category == COMPETE:
            if self.slot is None:
                self.slot = event
                action = 'admit'
            else:
                action = 'deny'
        row = dict(event=event, caller=caller, reason=reason, category=category, action=action,
                   after_denial=self.first_denial is not None, **details)
        self.requests.append(row)
        if action == 'deny' and self.first_denial is None:
            self.first_denial = event
        return row

    def decision(self, event, caller, kind, data):
        # Even a locally rejected edit may have generated dependent trials.
        self.decisions.append(dict(event=event, caller=caller, kind=kind, observed=data,
                                   inputs_uncertain=self.first_denial is not None))


def observe(stream, ledger):
    budget = Budget()
    records = {r['event']: r for r in ledger}
    owners = {0: (0, 'root')}
    originals, proposed = set(), set()
    expansions, pending = {}, {}
    scopes = []
    baseline = 0

    def compete(owner, reason, **details):
        row = budget.request(index, caller, reason, COMPETE, **details)
        # Multiple outer selectors use attempt zero for their callbacks.
        key = (owner, reason if reason in OUTER else None)
        pending.setdefault(key, []).append(row)

    for e, caller in stream:
        index, attempt, kind, d = e['id'], e['attempt'], e['kind'], e['data']
        if kind == 'attempt-start':
            stage, purpose = d['stage'], d['purpose']
            owners[attempt] = owners[d['parent']] if stage in STRUCTURAL else (attempt, stage)
            if purpose in ('batch-trial', 'grouped-finalization'):
                compete(attempt, stage)
        owner, stage = owners[attempt]
        if kind == 'inline-expansion':
            expansions[attempt] = {k: d[k] for k in ('caller', 'callee', 'sites')}
        elif kind == 'work-begin':
            name = d['name']
            scopes.append(name)
            if name in OUTER:
                if name == 'inline_candidate_materializations':
                    compete(attempt, 'inline', group=expansions.pop(attempt))
                else:
                    compete(attempt, name)
        elif kind == 'work-end':
            assert scopes.pop() == d['name']
        elif kind == 'snapshot' and d['stage'] == 'proposed':
            proposed.add(attempt)
        elif (kind in ('selection', 'inline-selection', 'stage', 'goal-comparison',
                       'aggregate-layout-fallback', 'sargs-link', 'row-address-link', 'copy-scalar-choice')
              or kind.endswith(('-group', '-result'))
              or (kind == 'attempt-end' and stage == 'address-outlining')):
            budget.decision(index, caller, kind, d)
            # Outcomes describe the unmodified run only. Never return the slot.
            name = {'constant-byte-product-result': 'constant-byte-products',
                    'inline-byte-product-result': 'inline-byte-products',
                    'aggregate-layout-fallback': 'aggregate_proposal_core_runs',
                    'direct-aggregate-result': 'aggregate_proposal_core_runs'}.get(kind, d.get('stage'))
            key = (attempt, name if name in OUTER else None)
            outcome = d.get('outcome')
            if kind in ('aggregate-layout-fallback', 'direct-aggregate-result'):
                outcome = 'rejected' if d.get('reason') else 'accepted'
            elif kind == 'attempt-end':
                outcome = d['status']
            elif 'accepted' in d:
                outcome = 'accepted' if d['accepted'] else 'rejected'
            if outcome and (kind != 'stage' or name in OUTER):
                for row in pending.pop(key, []):
                    row.update(observed=outcome, decision=index)
        if index not in records:
            continue
        r = records.pop(index)
        reason = r['reason']
        if r['kind'] == 'core':
            # Reference lowering and callbacks for already submitted proposals
            # are work inside the request, never another competing request.
            if reason == 'core_entry_baseline':
                baseline += 1
            elif reason in ('core_entry_family', 'core_entry_restore'):
                compete(owner, stage, core=reason)
            elif reason == 'core_entry_placement':
                assert (owner, None) in pending
            elif reason in ('core_entry_inline', 'core_entry_product'):
                assert any(s in OUTER for s in scopes)
            else:
                raise ValueError(f'unknown core request {r}')
        elif r['kind'] == 'selector':
            if stage not in LATE | PRE_HOME:
                raise ValueError(f'unreviewed selector {stage}')
            hit = r['status'] == 'hit'
            if stage in LATE and owner in originals and not hit:
                # The original has a successful OnceCell, so this must be
                # another owner (including a newly restored subset).
                compete(owner, stage, measurement=reason)
            else:
                budget.request(index, caller, reason, FIXED, reused=hit)
            originals.add(owner)
        elif r['kind'] == 'direct':
            if reason == 'late-cleanup-cost-and-layout':
                if owner in proposed:
                    compete(owner, stage, measurement=reason)
                else:
                    budget.request(index, caller, reason, FIXED)
            elif reason in ('inline-image', 'final-artifact', 'load-image'):
                budget.request(index, caller, reason, BYTES)
            else:
                raise ValueError(f'unreviewed byte request {r}')
        elif reason != 'parameter_home_trials':  # counted at batch-trial entry
            budget.request(index, caller, reason, LOCAL, reused=r['kind'] == 'reuse')
    assert baseline and not records and not scopes
    return budget


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('label')
    parser.add_argument('--final', action='store_true')
    opt = parser.parse_args()
    base = opt.work/opt.label
    proposals, totals = [], []
    for case, goal, _ in jobs(opt.work, opt.final):
        out = base/goal/case
        records, _ = audit(out)
        budget = observe(journal(out), records)
        dump(out/'budget.json', vars(budget))
        counts = Counter(r['category'] for r in budget.requests)
        totals.append(dict(case=case, goal=goal, **{k: counts[k] for k in (LOCAL, FIXED, BYTES, COMPETE)},
                           denied=max(0, counts[COMPETE]-1), decisions=len(budget.decisions),
                           uncertain=sum(r['inputs_uncertain'] for r in budget.decisions)))
        for r in budget.requests:
            if r['category'] != COMPETE:
                continue
            group = r.get('group', {})
            proposals.append(dict(case=case, goal=goal, event=r['event'], caller=r['caller'],
                                  request=r['reason'], action=r['action'], after_denial=r['after_denial'],
                                  observed=r.get('observed', ''), decision=r.get('decision', ''),
                                  inline_caller=group.get('caller', ''), callee=group.get('callee', ''),
                                  sites=group.get('sites', '')))
    matrix.write(base/'budget.csv', totals)
    if proposals:
        matrix.write(base/'proposals.csv', proposals)


if __name__ == '__main__':
    main()
