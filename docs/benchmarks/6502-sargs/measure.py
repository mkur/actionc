"""Measure traced MIR6502 compiler output against a matching images.py directory."""
from pathlib import Path
import csv
import hashlib
import json
import subprocess
import sys
import time

bench = Path(__file__).resolve().parent
compiler, images = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
with (bench.parent / '6502-byte-products/images.csv').open() as f:
    inputs = {r['program']+'-'+r['runtime']: r for r in csv.DictReader(f) if r['tree']=='clean'}
inputs['robot-cart'] = dict(inputs['robot-standalone'], runtime='cart')
work = ['materializations', 'parameter_home_trials', 'cross_call_home_trials',
        'sargs_trials', 'emission_invocations', 'inner_emission_probes']
(images / "trace").mkdir()
with (images / 'work.csv').open('x', newline='') as f:
    w = csv.writer(f, lineterminator='\n')
    w.writerow(['case','source_sha256','xex_bytes','xex_sha256',*work,'traced_seconds'])
    for case, r in sorted(inputs.items()):
        trace = images / 'trace' / case
        args = [compiler,'--backend','mir6502','--profile','modern','--origin',r['origin'],
                '--runtime',r['runtime'],'--trace-mir6502',trace,'--trace-routine','r0',
                '--trace-max-bytes','0','--emit-load']
        if r['program']=='robot':
            args.extend(['--module-path','samples/mr-robot/practice'])
        start = time.monotonic()
        result = subprocess.check_output([*args,r['source']])
        elapsed = time.monotonic()-start
        if result != (images/'mir6502'/(case+'.xex')).read_bytes():
            raise ValueError(f'Trace changed output for {case}')
        counts = json.loads((trace/'manifest.json').read_text())['work']
        w.writerow([case, hashlib.sha256(Path(r['source']).read_bytes()).hexdigest(),
                    len(result), hashlib.sha256(result).hexdigest(),
                    *(counts.get(k,0) for k in work), f'{elapsed:.3f}'])
        f.flush()
