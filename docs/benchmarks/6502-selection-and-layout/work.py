"""Reconcile standalone work at entry with callers and completed requests."""
from collections import Counter
import argparse
from pathlib import Path

from compare import dump, events, jobs, manifest, matrix

CORE = ('form_selection_passes', 'routines_lowered', 'prefix_hits', 'prefix_executions')
LAYOUT = ('layout_solves', 'layout_iterations', 'relaxation_iterations', 'sizing_walks',
          'byte_encodings', 'code_regions_visited')
PLAN = ('selector_plan_measurements', 'plan_form_passes', 'plan_layout_solves')
REUSE = ('selection_winner_reuses', 'winner_cost_reuses')
STRUCTURAL = {'core-materialization', 'core-with-helpers', 'candidate-materialization',
              'source-materialization', 'baseline-materialization', 'fallback-or-selected-replay',
              'emission-request', 'final-emission', 'emission'}


def journal(out):
    """Attach the enclosing selector independently of the immediate work site."""
    scopes = {0: ()}
    contexts = []
    for e, _ in events(out):
        k, a, d = e['kind'], e['attempt'], e['data']
        if k == 'attempt-start':
            scopes[a] = (*scopes[d['parent']], d['stage'])
        if k == 'work-begin':
            contexts.append(d['name'])
        chain = [s for s in (*contexts, *scopes[a]) if s not in STRUCTURAL]
        if k in ('work', 'work-begin', 'work-end', 'core-entry',
                 'attempt-start', 'attempt-end', 'selection', 'inline-selection',
                 'snapshot', 'final-layout', 'inline-expansion', 'stage', 'goal-comparison',
                 'aggregate-layout-fallback', 'sargs-link', 'row-address-link',
                 'copy-scalar-choice') or k.endswith(('-group', '-result')):
            yield e, '/'.join(chain) or 'root'
        if k == 'work-end':
            assert contexts.pop() == d['name']
    assert not contexts


def audit(out):
    if not __debug__:
        raise RuntimeError("run with assertions enabled")
    m = manifest(out)
    expected = Counter(m['work'])
    starts, cores, pending, executions = {}, {}, {}, {}
    planned = {}
    counts, records = Counter(), []

    def record(kind, reason):
        r = dict(event=e['id'], attempt=a, caller=caller, kind=kind, reason=reason)
        records.append(r)
        return r

    for e, caller in journal(out):
        k, a, d = e['kind'], e['attempt'], e['data']
        if k == 'attempt-start':
            starts[a] = d
            if d['stage'] == 'emission':
                parent = d['parent']
                r = pending.pop(parent, None)
                if r is None:
                    r = record('direct', starts[parent]['purpose'])
                r.update(emission=a, encoded_plan=d['purpose'] == 'encode-resolved-forms',
                         **dict.fromkeys(LAYOUT, 0))
                executions[a] = r
        elif k == 'attempt-end' and a in executions:
            executions[a]['status'] = d['status']
        elif k == 'core-entry':
            counts[d['reason']] += 1
            r = record('core', d['reason'])
            r.update(dict.fromkeys(CORE, 0))
            cores[a] = r
        elif k == 'work':
            site = d['site']
            counts[site] += 1
            if site in CORE:
                cores[a][site] += 1
            elif site in LAYOUT:
                executions[a][site] += 1
                counts['code_regions_visited'] += d.get('regions', 0)
                executions[a]['code_regions_visited'] += d.get('regions', 0)
            elif site == 'selector_measurement_requests':
                assert a not in pending
                start = starts[a]
                reason = start['purpose'] if start['stage'] == 'emission-request' else 'selector-view'
                pending[a] = record('selector', reason)
            elif site == 'selector_plan_measurements':
                r = pending.pop(a)
                r.update(status='planned', selector_plan_measurements=1)
                planned[a] = r
            elif site in PLAN:
                if a not in planned:
                    r = record('direct', starts[a]['purpose'])
                    r.update(status='planned')
                    planned[a] = r
                assert site not in planned[a]
                planned[a][site] = 1
            elif site == 'selector_measurement_hits':
                pending.pop(a)['status'] = 'hit'
            else:
                record('reuse' if site in REUSE else 'support', site)
        elif k == 'final-layout' and e['id'] == m['final_layout']:
            counts['occupied_end'] = d['occupied_end']
    assert not pending and all('status' in r for r in executions.values())
    occupied_end = counts.pop('occupied_end')
    for key in counts.keys() | set(CORE + LAYOUT + REUSE + PLAN):
        assert counts[key] == expected[key], (key, counts[key], expected[key])
    assert len(cores) == expected['materializations']
    assert len(executions) == expected['emission_invocations']
    assert counts['sizing_walks'] == expected['inner_emission_probes']
    assert counts['routines_lowered'] == counts['prefix_hits'] + counts['prefix_executions']
    assert counts['routines_lowered'] == expected['prefix_requests']
    assert all(r['form_selection_passes'] == 1 for r in cores.values())
    assert all(r['byte_encodings'] == 1 and r['layout_solves'] == int(not r['encoded_plan'])
               for r in executions.values())
    assert counts['plan_form_passes'] == counts['plan_layout_solves']
    assert counts['selector_measurement_requests'] == (
        counts['selector_measurement_hits'] + counts['selector_plan_measurements']
        + sum(r['kind'] == 'selector' for r in executions.values()))
    dump(out/'ledger.json', records)
    return records, occupied_end


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('label')
    parser.add_argument('--final', action='store_true')
    opt = parser.parse_args()
    base = opt.work/opt.label
    rows, totals = [], []
    for case, goal, _ in jobs(opt.work, opt.final):
        out = base/goal/case
        records, end = audit(out)
        keys = ('materializations', *CORE, 'selector_measurement_requests',
                'selector_measurement_hits', *REUSE, 'emission_invocations', *LAYOUT,
                *PLAN, 'cleanup_plan_measurements', 'inline_plan_readers', 'plan_reuses',
                'plan_coverage_checks', 'x_plan_unsupported', 'plan_layout_iterations',
                'plan_relaxation_iterations', 'plan_region_visits', 'plan_dependency_visits',
                'plan_shortening_trials', 'plan_reselected_blocks')
        counts = Counter(manifest(out)['work'])
        totals.append(dict(case=case, goal=goal, occupied_end=end,
                           **{k: counts[k] for k in keys},
                           proof_replays=sum(v for k, v in counts.items() if k.endswith('_replays')),
                           fallbacks=sum(v for k, v in counts.items() if k.endswith('_fallbacks'))))
        groups = {}
        for r in records:
            key = r['kind'], r['caller'], r['reason']
            values = groups.setdefault(key, Counter())
            values['requests'] += 1
            values['hits'] += r.get('status') == 'hit' or r['kind'] == 'reuse'
            for k in (*CORE, *LAYOUT, *PLAN):
                values[k] += r.get(k, 0)
        for (kind, caller, reason), group in groups.items():
            rows.append(dict(case=case, goal=goal, kind=kind, caller=caller, reason=reason, **group))
    matrix.write(base/'callers.csv', rows)
    matrix.write(base/'work.csv', totals)


if __name__ == '__main__':
    main()
