"""Measure serial, untraced -Os builds, alternating which compiler runs first."""
import csv
from pathlib import Path
import os
import subprocess
import sys
import time

root = Path(sys.argv[1])
sources = Path(__file__).parent.parent / '6502-constant-scaling/images.csv'
with sources.open(newline='') as stream:
    cases = {r['case']: r for r in csv.DictReader(stream)}


for runtime in ('cart', 'standalone'):
    cases[f'tndbg-{runtime}'] = dict(source='samples/tn/modern/TNDBG.ACT', origin='0x2C00')


with (root / 'compile-time.csv').open('w', newline='') as out:
    table = csv.writer(out, lineterminator='\n')
    table.writerow(['case', 'run', 'side', 'wall_ms', 'cpu_ms', 'max_rss_kib'])
    for run in range(1, 3):
        sides = ('base', 'final') if run % 2 else ('final', 'base')
        for case in ('tn-cart', 'tn-standalone', 'tndbg-cart', 'tndbg-standalone', 'robot-cart', 'robot-standalone'):
            row = cases[case]
            args = ['--module-path', 'samples/mr-robot/practice'] if case.startswith('robot-') else []
            image = root / 'timed.xex'
            for side in sides:
                start = time.monotonic()
                process = subprocess.Popen([root / side / 'actionc', '--mode', 'mir6502', '-Os', '--runtime',
                                case.rsplit('-', 1)[1], '--origin', row['origin'], *args,
                                '-o', image, row['source']], stderr=subprocess.DEVNULL)
                _, status, usage = os.wait4(process.pid, 0)
                process.returncode = os.waitstatus_to_exitcode(status)
                assert process.returncode == 0, (case, side)
                elapsed = time.monotonic() - start
                used = usage.ru_utime + usage.ru_stime
                rss = usage.ru_maxrss // (1024 if sys.platform == 'darwin' else 1)
                assert image.read_bytes() == (root / f'{side}-Os' / (case + '.xex')).read_bytes()
                table.writerow([case, run, side, round(elapsed * 1000), round(used * 1000), rss])
                out.flush()
