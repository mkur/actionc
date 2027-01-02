"""Publish warmed pairs separately from allocation probes and CPU samples."""
from itertools import combinations
from pathlib import Path
import sys

from pairs import HERE, MODES, POLICIES, jobs, series
from evidence import save
from publish import batches, item
from report import rows


def paired(work, controls):
    for prefix in POLICIES:
        for part, labels, selected in series(work, prefix):
            if controls and part != 'controls':
                continue
            for pair in combinations(labels, 2):
                key = '-'.join(pair)
                data = rows(work / f'{key}.{part}.csv')
                for case, goal, _ in selected:
                    group = [r for r in data if (r['case'], r['goal']) == (case, goal)]
                    medians = batches(group, pair)
                    before, after = [r['median_s'] for r in medians]
                    if min(before, after) <= 0:
                        raise ValueError(f'nonpositive timing for {key}')
                    yield (dict(pair=key, case=case, goal=goal,
                                left_s=before, right_s=after,
                                change_pct=round(100 * (after / before - 1), 2),
                                samples_per_build=medians[0]['samples'],
                                left_rss_kib=medians[0]['rss_kib'],
                                right_rss_kib=medians[1]['rss_kib']),
                           [dict(pair=key, **r) for r in group])
                if {(r['case'], r['goal']) for r in data} != {(c, g) for c, g, _ in selected}:
                    raise ValueError(f'extra or missing cases in {key}')


def publish(work, dest, controls=False):
    profiles, allocations = [], []
    for prefix in POLICIES:
        for mode in MODES:
            label = prefix + mode
            root = work / label
            for case, goal, _ in jobs(work):
                sample = item_profile(root, label, case)
                profiles.append(sample)
            if mode in ('Fresh', 'Delta'):
                for case, goal, _ in jobs(work, True):
                    record = item(root / 'allocations.csv', case, goal)
                    if goal == 'O2' and case != 'robot-standalone':
                        sample = item_profile(root, label, case)
                        if sample['requests'] != record['requests']:
                            raise ValueError(f'allocation count changed at {root} {case}')
                    allocations.append(dict(build=label, **{k: v for k, v in record.items()
                                                           if k != 'bins'}))
    samples, times = [], []
    for result, raw in paired(work, controls):
        times.append(result)
        samples.extend(raw)
    for name, table in [('profiles', profiles), ('allocations', allocations),
                        ('samples', samples), ('times', times)]:
        save(dest / (name + '.csv'), table)


def item_profile(root, label, case):
    [sample] = [r for r in rows(root / 'profile.csv')
                if (r['build'], r['case']) == (label, case)]
    if not int(sample['samples']) or int(sample['samples']) != sum(
            int(v) for key, v in sample.items()
            if key not in ('build', 'case', 'samples', 'requests', 'bytes', 'peak')):
        raise ValueError(f'bad CPU sample count in {label} {case}')
    return sample


if __name__ == '__main__':
    publish(Path(sys.argv[1]), HERE, '--controls' in sys.argv[2:])
