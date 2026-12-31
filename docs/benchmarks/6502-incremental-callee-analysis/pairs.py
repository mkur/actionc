"""One serial stream per policy. Share control samples across all direct pairs."""
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-procedure-compilation'))
from controls import jobs
from timing import time_cases

POLICIES = {'S': 'Strict', 'E': 'Estimated'}
MODES = {'Base': 'pre-change', 'Fresh': 'fresh', 'Local': 'identical', 'Delta': 'incremental'}


def series(work, prefix):
    controls = list(jobs(work))
    others = [job for job in jobs(work, True) if job not in controls]
    if (len(controls), len(others)) != (2, 7):
        raise ValueError('incomplete standalone workload')
    labels = tuple(prefix + mode for mode in MODES)
    return [('controls', labels, controls), ('matrix', (labels[1], labels[3]), others)]


def measure(work):
    from itertools import combinations
    for part in (0, 1):
        for prefix in POLICIES:
            name, labels, selected = series(work, prefix)[part]
            time_cases(work, labels, cases=selected)
            # Fresh vs incremental occurs in both subsets. Keep the samples
            # separate until the report checks all nine cases.
            for pair in combinations(labels, 2):
                path = work / ('-'.join(pair) + '.csv')
                path.replace(path.with_suffix('.' + name + '.csv'))


if __name__ == '__main__':
    measure(Path(sys.argv[1]))
