"""Measure serial, untraced -Os builds, alternating which compiler runs first."""
import csv
from pathlib import Path
import resource
import subprocess
import sys
import time

root = Path(sys.argv[1])
sources = Path(__file__).parent.parent / '6502-constant-scaling/images.csv'
with sources.open(newline='') as stream:
    cases = {r['case']: r for r in csv.DictReader(stream)}


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


with (root / 'compile-time.csv').open('w', newline='') as out:
    table = csv.writer(out, lineterminator='\n')
    table.writerow(['case', 'run', 'side', 'wall_ms', 'cpu_ms'])
    for run in range(1, 5):
        sides = ('base', 'final') if run % 2 else ('final', 'base')
        for case in ('tn-cart', 'tn-standalone', 'allocate-cart', 'robot-cart', 'robot-standalone'):
            row = cases[case]
            args = ['--module-path', 'samples/mr-robot/practice'] if case.startswith('robot-') else []
            image = root / 'timed.xex'
            for side in sides:
                start, before = time.monotonic(), cpu()
                subprocess.run([root / side / 'actionc', '--mode', 'mir6502', '-Os', '--runtime',
                                case.rsplit('-', 1)[1], '--origin', row['origin'], *args,
                                '-o', image, row['source']], check=True, stderr=subprocess.DEVNULL)
                elapsed, used = time.monotonic() - start, cpu() - before
                assert image.read_bytes() == (root / f'{side}-Os' / (case + '.xex')).read_bytes()
                table.writerow([case, run, side, round(elapsed * 1000), round(used * 1000)])
                out.flush()
