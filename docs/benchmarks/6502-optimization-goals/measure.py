"""Measure previously built compiler/inspection pairs. Run from repository root."""
from concurrent.futures import ThreadPoolExecutor
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

here = Path(__file__).parent
rows = list(csv.DictReader((here.parent / '6502-constant-scaling/images.csv').open()))
for runtime in ('cart', 'standalone'):
    rows.append(dict(case=f'tndbg-{runtime}', source='samples/tn/modern/TNDBG.ACT', origin='0x2C00'))
binary, directory, *flags = sys.argv[1:]
out = Path(directory)
out.mkdir(exist_ok=True, parents=True)


def measure(row):
    name = row['case']
    args = ['--runtime', name.rsplit('-', 1)[1], '--origin', row['origin'], *flags]
    if name.startswith('robot-'):
        args += ['--module-path', 'samples/mr-robot/practice']
    source = row['source']
    listing = out / (name + '.asm')
    xex = out / (name + '.xex')
    before = time.monotonic()
    subprocess.run([binary, '--mode', 'mir6502', *args, '--listing', listing,
                    '-o', xex, source], check=True)
    elapsed = time.monotonic() - before
    trace = out / name
    with (out / (name + '.map')).open('wb') as stream:
        subprocess.run([binary + '-emit', '--profile', 'modern', '--backend', 'mir6502',
                        *args, '--emit-map', '--trace-mir6502', trace,
                        '--trace-max-bytes', '65536', source], stdout=stream, check=True)
    work = json.loads((trace / 'manifest.json').read_text())['work']
    image = xex.read_bytes()
    print(name, len(image), round(elapsed, 2), flush=True)
    return [name, row['origin'], len(image), hashlib.sha256(image).hexdigest(),
            work.get('inline_trials', 0), work.get('materializations', 0),
            work.get('emission_invocations', 0), work.get('outline_trials', 0),
            round(elapsed, 3)]


with ThreadPoolExecutor(4) as pool, (out / 'images.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow('case origin bytes sha256 inline_trials materializations emissions outline_trials seconds'.split())
    writer.writerows(pool.map(measure, rows))
