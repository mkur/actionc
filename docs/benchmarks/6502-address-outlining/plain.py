"""Retain both successful artifacts and baseline diagnostics with peepholes disabled."""
from concurrent.futures import ThreadPoolExecutor
import csv
from pathlib import Path
import subprocess
import sys

binary, directory = sys.argv[1:]
out = Path(directory)
out.mkdir(exist_ok=True)
with Path('docs/benchmarks/6502-constant-scaling/images.csv').open(newline='') as stream:
    cases = list(csv.DictReader(stream))
cases.extend(dict(case=f'tndbg-{rt}', source='samples/tn/modern/TNDBG.ACT', origin='0x2C00')
             for rt in ['cart', 'standalone'])


def run(row):
    name = row['case']
    args = ['--runtime', name.rsplit('-', 1)[1], '--origin', row['origin'], '-Os']
    if name.startswith('robot-'):
        args += ['--module-path', 'samples/mr-robot/practice']
    stem = out / name
    build = subprocess.run([binary, '--mode', 'mir6502', *args, '--listing', stem.with_suffix('.asm'),
                            '-o', stem.with_suffix('.xex'), row['source']], capture_output=True)
    with stem.with_suffix('.map').open('wb') as stream:
        inspect = subprocess.run([binary + '-emit', '--profile', 'modern', '--backend', 'mir6502', *args,
                                  '--emit-map', '--trace-mir6502', stem, '--trace-max-bytes', '65536',
                                  row['source']], stdout=stream, stderr=subprocess.PIPE)
    assert build.returncode >= 0 and inspect.returncode >= 0
    assert (build.returncode == 0) == (inspect.returncode == 0), name
    if build.returncode:
        assert b'pre-emission' in build.stderr, (name, build.stderr[:500])
        stem.with_suffix('.err').write_bytes(build.stderr)
        stem.with_suffix('.trace-err').write_bytes(inspect.stderr)
    print(name, build.returncode, inspect.returncode, flush=True)


with ThreadPoolExecutor(4) as pool:
    list(pool.map(run, cases))
