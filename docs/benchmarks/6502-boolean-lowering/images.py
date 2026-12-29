"""Measure four fixed cases with the retained baseline and two release compilers."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import csv
import json
import os
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / '6502-bounded-selection'))
from matrix import inputs, jobs, write

CASES = ('robot-standalone', 'robot-full', 'tn-cart', 'tn-standalone')


def measure(work, build, job):
    case, goal, args = job
    stem = work / build / goal / case
    stem.parent.mkdir(exist_ok=True)
    for flag in ['--listing', '-o']:
        idx = args.index(flag)
        del args[idx:idx+2]
    with stem.with_suffix('.log').open('wb') as log:
        subprocess.run([work / build / 'actionc', *args, '--listing', stem.with_suffix('.asm'),
                        '-o', stem.with_suffix('.xex')], check=True, stderr=log,
                       env={**os.environ, 'ACTIONC_MIR6502_PEEPHOLES': 'sites'})
    data = stem.with_suffix('.xex').read_bytes()
    original = (work / 'A' / goal / case).with_suffix('.xex').read_bytes()
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        trace = Path(tmp) / 'trace'
        cmd = [work / build / 'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
               *args[2:], '--trace-mir6502', trace, '--trace-max-bytes', '0', '--emit-load']
        assert subprocess.check_output(cmd) == data
        counters = json.loads((trace / 'manifest.json').read_text())['work']
    stem.with_suffix('.json').write_text(json.dumps(counters, indent=2))
    names = ('materializations', 'emission_invocations', 'inner_emission_probes', 'prefix_hits',
             'prefix_requests', 'inline_trials', 'inline_early_declines')
    row = dict(build=build, case=case, goal=goal, xex=len(data), delta=len(data)-len(original),
               sha256=sha256(data).hexdigest(), **{k: counters.get(k, 0) for k in names})
    print(row, flush=True)
    return row


if __name__ == '__main__':
    work, build = Path(sys.argv[1]), sys.argv[2]
    assert __debug__ and build in ('B', 'C')
    with (work / 'inputs.csv').open(newline='') as f:
        manifest = list(csv.DictReader(f))
    assert inputs(work) == manifest
    with ThreadPoolExecutor(3) as pool:
        rows = list(pool.map(lambda job: measure(work, build, job),
                             (job for job in jobs(work) if job[0] in CASES)))
    assert inputs(work) == manifest and len(rows) == 12
    write(work / build / 'images.csv', rows)
