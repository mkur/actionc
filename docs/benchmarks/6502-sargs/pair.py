"""Interleave untraced control and candidate builds and check both against the pinned XEX."""
import csv
import hashlib
from pathlib import Path
import subprocess
import sys
import time

bench = Path(__file__).resolve().parent
reference, candidate = [Path(arg).resolve() for arg in sys.argv[1:]]
with (bench.parent / '6502-byte-products/images.csv').open() as f:
    inputs = {r['program']+'-'+r['runtime']: r for r in csv.DictReader(f) if r['tree']=='clean'}
inputs['robot-cart'] = dict(inputs['robot-standalone'], runtime='cart')
with (bench / 'matrix.csv').open() as f:
    hashes = {r['case']:r['xex_sha256'] for r in csv.DictReader(f)}
out = csv.writer(sys.stdout, lineterminator='\n')
out.writerow(['case','generic_seconds','selected_seconds'])
for i, (case, row) in enumerate(sorted(inputs.items())):
    args = ['--backend','mir6502','--profile','modern','--origin',row['origin'],
            '--runtime',row['runtime'],'--emit-load']
    if row['program']=='robot':
        args.extend(['--module-path','samples/mr-robot/practice'])
    elapsed = {}
    for compiler in ([reference, candidate] if i%2 else [candidate, reference]):
        start = time.monotonic()
        result = subprocess.check_output([compiler,*args,row['source']])
        elapsed[compiler] = time.monotonic()-start
        if hashlib.sha256(result).hexdigest() != hashes[case]:
            raise ValueError(f'Unexpected output for {case} from {compiler}')
    out.writerow([case,f'{elapsed[reference]:.3f}',f'{elapsed[candidate]:.3f}'])
    sys.stdout.flush()
