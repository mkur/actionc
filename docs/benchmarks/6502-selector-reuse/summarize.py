"""Show medians, ranges and paired differences in the recorded CLI timings."""
from collections import defaultdict
import csv
from pathlib import Path
from statistics import median
import sys

from time_cli import CASES, VERSIONS


def summarize(path):
    data = defaultdict(dict)
    with path.open() as stream:
        for record in csv.DictReader(stream):
            values = data[record['case'], record['version']]
            assert record['round'] not in values
            values[record['round']] = tuple(float(record[k]) for k in ('wall_s', 'cpu_s', 'rss_mib'))
    for case in CASES:
        print(case, 'wall median/min/max, CPU median, RSS median/peak')
        for version in VERSIONS:
            series = data[case, version]
            assert set(series) == set('123456')
            wall, cpu, rss = zip(*series.values())
            print(version, *(f'{x:.3f}' for x in (
                median(wall), min(wall), max(wall), median(cpu), median(rss), max(rss)
            )))
        for control, trial in [('base', 'one'), ('one', 'two'), ('base', 'two')]:
            before = data[case, control]
            after = data[case, trial]
            wall = [before[i][0] - after[i][0] for i in before]
            cpu = [before[i][1] - after[i][1] for i in before]
            print(f'{control} → {trial}: {median(wall)*1000:.2f} ms wall, '
                  f'{median(cpu)*1000:.2f} ms CPU, {sum(x > 0 for x in wall)}/6 faster')


if __name__ == '__main__':
    summarize(Path(sys.argv[1]))
