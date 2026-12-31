"""Recheck noisy standalone comparisons, with C first in the warm-up."""
from pathlib import Path
from statistics import median
import subprocess
import sys

from report import records

measure = Path(__file__).resolve().parents[1] / '6502-bounded-selection/measure.py'


def noisy(rows):
    assert len(rows) == 108
    for case, goal in dict.fromkeys((r['case'], r['goal']) for r in rows):
        assert case in ('robot-full', 'robot-standalone', 'tn-standalone')
        groups = [[r['wall_s'] for r in rows if r['round'] and
                   (r['case'], r['goal'], r['build']) == (case, goal, b)] for b in 'ABC']
        assert all(len(group) == 3 for group in groups)
        a, _, c = map(median, groups)
        if c > 1.02*a or any(max(g) > 1.05*min(g) for g in groups):
            yield case, goal


if __name__ == '__main__':
    assert __debug__
    work = Path(sys.argv[1])
    for case, goal in noisy(records(work / 'timing.jsonl')):
        subprocess.run([sys.executable, measure, work, '--builds', 'CA', '--goals', goal,
                        '--cases', case, '--output', work / f'repeat-{case}-{goal}.jsonl'],
                       check=True)
