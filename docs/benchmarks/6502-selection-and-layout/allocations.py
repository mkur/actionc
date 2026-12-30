"""Measure standalone allocations separately on each build's qualified outputs."""
from pathlib import Path
import json
import subprocess as sp
import sys

from compare import check_bytes, jobs, matrix, run
from probes import link


def allocations(work, label):
    build = work/label
    link(build, work/f'target-{label}'/'release/deps', 'alloc')
    rows = []
    for case, goal, args in jobs(work, True):
        dest = build/goal/case
        image = build/'alloc.xex'
        result = run([build/'alloc', *args, '-o', image], stdout=sp.PIPE, stderr=sp.PIPE)
        check_bytes(image.read_bytes(), dest/'xex')
        check_bytes(result.stderr, dest/'diagnostics')
        rows.append(dict(case=case, goal=goal, **json.loads(result.stdout)))
    matrix.write(build/'allocations.csv', rows)


if __name__ == '__main__':
    for name in sys.argv[2:]:
        allocations(Path(sys.argv[1]), name)
