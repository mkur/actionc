"""Rebuild compiler outputs for the three word-result qualification stages."""
import csv
import hashlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys

here = Path(__file__).parent
out = Path(sys.argv[1])
variants = ('control', 'arithmetic', 'all')
expected = {r['case']: r['sha256_after'] for r in csv.DictReader(open(
    here.parent / '6502-register-value-reuse/fused-compare-repair.csv'))}
rows = list(csv.DictReader(open(here.parent / '6502-constant-scaling/images.csv')))
assert len(rows) == len(expected) == 30


def build(row):
    name = row['case']
    args = ['--mode', 'mir6502', '--runtime', name.rsplit('-', 1)[1]]
    if name.startswith('robot-'):
        args += ['--module-path', 'samples/mr-robot/practice']
    for variant in variants:
        binary = out / (variant + '-bin')
        for folder, origin in [(out, row['origin']), (out/'alt', '0x3080')]:
            if folder != out and not name.startswith(('boing-', 'lander-')):
                continue
            stem = folder / variant / name
            stem.parent.mkdir(exist_ok=True, parents=True)
            subprocess.run([binary, *args, '--origin', origin, '--listing', stem.with_suffix('.asm'),
                            '-o', stem.with_suffix('.xex'), row['source']], check=True)


def measure(row):
    name = row['case']
    images = [(out/v/(name+'.xex')).read_bytes() for v in variants]
    control, _, final = images
    assert hashlib.sha256(control).hexdigest() == expected[name], name
    assert len(final) < len(control) or final == control, name
    return [name, row['origin'], *map(len, images), len(final)-len(control),
            hashlib.sha256(final).hexdigest()]


if sys.argv[2:] != ['--measure-only']:
    with ThreadPoolExecutor(4) as workers:
        list(workers.map(build, rows))
(out/'sites.csv').write_bytes((here/'sites.csv').read_bytes())
with (out/'linked.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow(['case', 'origin', *variants, 'delta', 'sha256'])
    writer.writerows(map(measure, rows))
