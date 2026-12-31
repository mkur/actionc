"""Collect three standalone cases at three goals with one prebuilt compiler."""
from concurrent.futures import ThreadPoolExecutor
import csv
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-boolean-lowering'))
sys.path.insert(0, str(HERE.parent / '6502-direct-returns'))
from images import inputs, jobs, measure, write
from decisions import decisions


def read(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def collect(work, build, observer=None):
    assert __debug__ and build in ('A', 'B', 'C')
    manifest = inputs(work)
    assert len(manifest) == 42 and manifest == read(HERE / 'inputs.csv')
    if build == 'A':
        write(work / 'inputs.csv', manifest)
    assert read(work / 'inputs.csv') == manifest
    cases = [j for j in jobs(work) if j[0] in ('robot-full', 'robot-standalone', 'tn-standalone')]
    assert len(cases) == 9
    assert all(a[a.index('--runtime')+1] == 'standalone' for _, _, a in cases)
    games = [job for job in cases if job[0].startswith('robot')]
    if observer:
        for case, goal, args in games:
            if goal != 'O3':
                continue
            out = work / build / ('inspection-' + case)
            out.mkdir(exist_ok=True)
            args[args.index('-o')+1] = out / 'out.xex'
            args[args.index('--listing')+1] = out / 'out.asm'
            subprocess.run([observer, *args], check=True,
                           env={**os.environ, 'ACTIONC_OBSERVER': str(out)})
            assert (out / 'out.xex').read_bytes() == (work / build / goal / (case+'.xex')).read_bytes()
        return

    with ThreadPoolExecutor(3) as pool:
        rows = list(pool.map(lambda job: measure(work, build, job),
                             [(c, g, a.copy()) for c, g, a in cases]))
        write(work / build / 'images.csv', rows)
        if build == 'A':
            prior = read(HERE.parent / '6502-direct-returns/images.csv')
            expected = {(r['case'], r['goal']): r['sha256'] for r in prior if r['build'] == 'C'}
            assert all(r['sha256'] == expected[r['case'], r['goal']] for r in rows)
        with (work / (build+'-decisions.jsonl')).open('w') as stream:
            for record in pool.map(decisions, [(work, build, *j) for j in games]):
                print(json.dumps(record), file=stream)


if __name__ == '__main__':
    collect(Path(sys.argv[1]), *sys.argv[2:])
