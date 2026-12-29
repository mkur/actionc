"""Reconcile artifacts, report checks and paired timings. Fail on missing evidence."""
import argparse
import csv
from collections import defaultdict
import json
from pathlib import Path
from statistics import median

import matrix
from measure import CASES


def records(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def read_rows(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def products(work, dest):
    images = [records(work / b / 'images.csv') for b in 'ABCD']
    assert len(images[0]) == len(set((r['case'], r['goal']) for r in images[0])) == 189
    for other in images[1:]:
        assert images[0] == other
    matrix.write(dest / 'images.csv', images[0])


def observations(path, dest):
    rows = read_rows(path)
    cases = defaultdict(dict)
    for r in rows:
        cases[r['case'], r['goal']][r['build']] = r
    assert len(cases) == 189 and len(rows) == 756
    results = []
    for (case, goal), versions in sorted(cases.items()):
        for base, reuse in [('A', 'B'), ('C', 'D')]:
            before, after = versions[base], versions[reuse]
            for field in ('product', 'decisions', 'reports', 'materializations'):
                assert before[field] == after[field], (case, goal, reuse, field)
            assert after['prefix_requests'] == after['prefix_executions'] + after.get('prefix_hits', 0)
            results.append(dict(case=case, goal=goal, builds=base+reuse,
                                **{k: after[k] for k in ('product', 'decisions', 'reports')},
                                **{k: after.get(k, 0) for k in (
                                    'selection_schedules', 'materializations', 'inline_trials',
                                    'selection_batches', 'selection_restorations', 'core_entry_placement',
                                    'core_entry_product', 'emission_invocations', 'inner_emission_probes',
                                    'prefix_requests', 'prefix_executions', 'prefix_hits', 'prefix_miss_cold',
                                    'prefix_miss_layout', 'prefix_miss_private', 'prefix_miss_settings',
                                    'prefix_miss_routine', 'prefix_miss_id', 'prefix_bypass_machine',
                                    'prefix_retained_bytes_min')}))
    matrix.write(dest / 'observations.csv', results)
    fields = ['prefix_context_ns', 'prefix_compare_ns', 'prefix_copy_ns',
              'prefix_execution_ns', 'prefix_retained_bytes_min']
    matrix.write(dest / 'profiling.csv', [
        dict(case=case, goal=goal, build=b, **{k: versions[b].get(k, 0) for k in fields})
        for (case, goal), versions in sorted(cases.items()) if case in CASES for b in 'ABCD'
    ])


def counters(path, dest):
    rows = read_rows(path)
    assert len(rows) == len({(r['case'], r['goal'], r['build']) for r in rows}) == 60
    fields = ['selection_schedules', 'inline_trials', 'selection_batches', 'selection_restorations',
              'materializations', 'core_entry_reference', 'core_entry_baseline',
              'core_entry_inline', 'core_entry_family', 'core_entry_restore', 'core_entry_placement',
              'core_entry_product', 'aggregate_control_core_runs', 'aggregate_proposal_core_runs',
              'emission_invocations', 'inner_emission_probes', 'winner_cost_reuses',
              'core_callee_scope_fallbacks', 'core_callee_summary_builds', 'prefix_requests',
              'prefix_executions', 'prefix_hits', 'prefix_miss_cold', 'prefix_miss_layout',
              'prefix_miss_private', 'prefix_miss_settings', 'prefix_miss_routine', 'prefix_miss_id',
              'prefix_bypass_machine', 'prefix_bypass_disabled']
    expected = {(c, g, b) for c in CASES for g in matrix.GOALS for b in 'ABCD'}
    assert {(r['case'], r['goal'], r['build']) for r in rows} == expected
    results = []
    for r in sorted(rows, key=lambda x: (x['case'], x['goal'], x['build'])):
        assert r['prefix_requests'] == r['prefix_executions'] + r.get('prefix_hits', 0)
        if r['build'] in 'CD':
            assert r['core_entry_baseline'] == r['selection_schedules']
            assert r.get('core_entry_inline', 0) <= r.get('inline_trials', 0)
            assert r.get('core_entry_family', 0) <= r.get('selection_batches', 0)
            assert r.get('core_entry_restore', 0) <= r.get('selection_restorations', 0)
        results.append(dict(case=r['case'], goal=r['goal'], build=r['build'],
                            **{k: r.get(k, 0) for k in fields}))
    matrix.write(dest / 'work.csv', results)


def timings(path, dest, normal=False):
    rows = read_rows(path)
    builds = 'R' if normal else 'ABCD'
    expected = {(c, g, b, n) for c in CASES for g in matrix.GOALS for b in builds for n in range(4)}
    assert len(rows) == len(expected)
    assert {(r['case'], r['goal'], r['build'], r['round']) for r in rows} == expected
    hashes = {(r['case'], r['goal']): r['sha256'] for r in records(dest / 'images.csv')}
    assert all(r['sha256'] == hashes[r['case'], r['goal']] for r in rows)
    groups = defaultdict(list)
    for r in rows:
        if r['round']:
            groups[r['case'], r['goal'], r['build']].append(r)
    results = []
    for (case, goal, build), group in sorted(groups.items()):
        assert sorted(r['round'] for r in group) == [1, 2, 3]
        times = [r['wall_s'] for r in group]
        wall = median(times)
        lines = group[0]['lines']
        results.append(dict(case=case, goal=goal, build=build, lines=lines,
                            median_s=round(wall, 5), min_s=round(min(times), 5), max_s=round(max(times), 5),
                            cpu_s=round(median(r['cpu_s'] for r in group), 5),
                            peak_kib=max(r['rss_kib'] for r in group), lines_s=round(lines/wall, 2)))
    matrix.write(dest / ('release-rounds.csv' if normal else 'rounds.csv'), rows)
    matrix.write(dest / ('release.csv' if normal else 'timings.csv'), results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('--profiles', type=Path)
    parser.add_argument('--counts', type=Path)
    parser.add_argument('--timings', type=Path)
    parser.add_argument('--release', type=Path, help='Normal release recheck with --builds R')
    parser.add_argument('--dest', type=Path, default=matrix.HERE)
    options = parser.parse_args()
    products(options.work, options.dest)
    if options.profiles:
        observations(options.profiles, options.dest)
    if options.counts:
        counters(options.counts, options.dest)
    if options.timings:
        timings(options.timings, options.dest)
    if options.release:
        timings(options.release, options.dest, normal=True)


if __name__ == '__main__':
    main()
