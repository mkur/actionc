"""One serial stream of warmed alternating runs, shared by all three pairs."""
from itertools import combinations
from pathlib import Path
from statistics import median
import sys

from evidence import save
from compare import check_bytes, jobs, matrix, read
from measure import run_timed


def repeat(before, after):
    return (any(max(t) > min(t)*1.05 for t in (before, after))
            or median(after) > median(before)*1.02)


def time_cases(work, labels=('B', 'Priority', 'Goal'), *, cases=None):
    if len(labels)<2 or len(set(labels))!=len(labels):
        raise ValueError('supply at least two distinct builds')
    samples = {pair: [] for pair in combinations(labels, 2)}
    for label in labels:
        folder = work / label
        for name, digest in read(folder/'source.json')['hashes'].items():
            if matrix.digest(folder/name) != digest:
                raise ValueError(f'stale binary or patch in {folder}')
    workload = jobs(work, True) if cases is None else cases
    for case, goal, args in workload:
        inputs = [read(work/label/goal/case/'input.json') for label in labels]
        if any(data != inputs[0] or data['args'] != list(args)
               or data['inputs'] != matrix.digest(work/'inputs.csv') for data in inputs):
            raise ValueError(f'unmatched inputs at {case} {goal}')
        pending = list(samples)
        for reverse in (False, True):
            order = tuple(label for label in labels if any(label in p for p in pending))
            if not order:
                break
            if reverse:
                order = order[::-1]
            times = {key: [] for key in order}
            for n in range(4):
                for label in order if n % 2 else order[::-1]:
                    dest = work/label
                    path = dest/'timed.xex'
                    usage = run_timed(dest/'actionc', args, path)
                    check_bytes(path.read_bytes(), dest/goal/case/'xex')
                    if n:
                        times[label].append(usage['wall_s'])
                        item = dict(case=case, goal=goal, build=label,
                                    reverse=int(reverse), round=n, **usage)
                        for pair in pending:
                            if label in pair:
                                samples[pair].append(item)
            pending = [pair for pair in pending if repeat(*(times[k] for k in pair))]
            print(case, goal, int(reverse), {k: round(median(v), 4) for k, v in times.items()},
                  flush=True)
        for pair, data in samples.items():
            save(work/('-'.join(pair)+'.csv'), data)


if __name__ == '__main__':
    time_cases(Path(sys.argv[1]), tuple(sys.argv[2:]) or ('B', 'Priority', 'Goal'))
