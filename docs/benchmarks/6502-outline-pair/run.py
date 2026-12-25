"""Measure the instrumented build in a disposable archive, from its root."""
from concurrent.futures import ThreadPoolExecutor
import csv
import hashlib
import os
from pathlib import Path
import subprocess

work = Path.cwd().parent
compiler = work / 'target/release/actionc'
assert 'PAIR_AUDIT' in Path('src/mir6502/outline.rs').read_text()
cases = list(csv.DictReader(Path('docs/benchmarks/6502-constant-scaling/images.csv').open()))
cases.extend(dict(case=f'tndbg-{rt}', source='samples/tn/modern/TNDBG.ACT', origin='0x2C00')
             for rt in ('cart', 'standalone'))
stock = {r['case']: r for r in csv.DictReader(Path('docs/benchmarks/6502-outline-stack/images.csv').open())
         if r['mode'] == 'both'}
assert len(stock) == len(cases) == 32


def measure(job):
    row, mode = job
    case = row['case']
    dest = work / mode / case
    dest.parent.mkdir(exist_ok=True)
    env = dict(os.environ, PAIR_AUDIT=mode, ACTIONC_TN_HOME_CYCLES='1')
    args = ['--runtime', case.rsplit('-', 1)[1], '--origin', row['origin'], '-Os']
    if case.startswith('robot-'):
        args.extend(['--module-path', 'samples/mr-robot/practice'])
    obj, listing = dest.with_suffix('.xex'), dest.with_suffix('.asm')
    with dest.with_suffix('.log').open('wb') as log:
        subprocess.run([compiler, '--mode', 'mir6502', *args, '--listing', listing,
                        '-o', obj, row['source']], env=env, stderr=log, check=True)
    if mode == 'base':
        assert hashlib.sha256(obj.read_bytes()).hexdigest() == stock[case]['sha256'], case
    if case.startswith('tn'):
        def exercise(stem):
            return subprocess.run([work / 'measure', stem], env=env, check=True,
                                  stderr=subprocess.PIPE).stderr

        result = exercise(dest)
        other = work / 'crlf' / mode / case
        other.parent.mkdir(parents=True, exist_ok=True)
        other.with_suffix('.xex').write_bytes(obj.read_bytes())
        other.with_suffix('.asm').write_bytes(listing.read_text().replace('\n', '\r\n').encode())
        assert result == exercise(other)
        dest.with_suffix('.vm').write_bytes(result)
    print(case, mode, obj.stat().st_size, flush=True)


if __name__ == '__main__':
    jobs = [(r, m) for r in cases for m in ['base', 'pairs', 'all']]
    jobs.extend((r, m) for r in cases if r['case'].startswith('tn')
                for m in ['second', 'small', 'scale'])
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(measure, jobs))
