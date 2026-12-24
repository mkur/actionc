"""Reproduce the 30 release listings and query proofs without selecting new code."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import csv
import hashlib
import subprocess
import sys

here = Path(__file__).parent
out = Path(sys.argv[1])
base = out / 'base'
base.mkdir(exist_ok=True)
expected = {r['case']: r['sha256_after'] for r in csv.DictReader(open(
    here.parent / '6502-register-value-reuse/fused-compare-repair.csv'))}
rows = list(csv.DictReader(open(here.parent / '6502-constant-scaling/images.csv')))
assert len(rows) == len(expected) == 30


def build(row):
    name = row['case']
    args = ['--runtime', name.rsplit('-', 1)[1], '--origin', row['origin']]
    if name.startswith('robot-'):
        args += ['--module-path', 'samples/mr-robot/practice']
    stem = base / name
    exe = stem.with_suffix('.xex')
    subprocess.run(['target/release/actionc', '--mode', 'mir6502', *args,
                    '--listing', stem.with_suffix('.asm'), '-o', exe, row['source']], check=True)
    assert hashlib.sha256(exe.read_bytes()).hexdigest() == expected[name], name
    cli = out / 'tree/target/release/actionc-emit'
    with stem.with_suffix('.mir').open('wb') as mir, stem.with_suffix('.log').open('wb') as log:
        subprocess.run([cli, '--profile', 'modern', '--backend', 'mir6502',
                        '--emit-materialized-mir6502', *args, row['source']],
                       stdout=mir, stderr=log, check=True)
    return name


with ThreadPoolExecutor(4) as workers:
    for case in workers.map(build, rows):
        print(case, flush=True)
