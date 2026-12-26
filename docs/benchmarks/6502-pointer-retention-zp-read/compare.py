"""Check the production binaries against both archived sides of the audit."""
import csv
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import subprocess
import sys

audit = Path(__file__).resolve().parent.parent / '6502-address-across-calls'
sys.path.insert(0, str(audit))
from collect import matrix, extras, options, work
from focused import cases


def compile_image(row, goal, dest, default=False):
    stem = work / dest / row['case']
    stem.parent.mkdir(exist_ok=True)
    opts = options(row, goal)
    if default:
        opts.remove('-' + goal)
    subprocess.run([work / 'new/actionc', '--mode', 'mir6502', *opts, '--listing',
                    stem.with_suffix('.asm'), '-o', stem.with_suffix('.xex'), row['source']], check=True)
    return stem.with_suffix('.xex').read_bytes()


def compare(r):
    name, goal = r['case'], r['goal']
    row = sources[name]
    before = (work / ('base-' + goal) / (name + '.xex')).read_bytes()
    after = compile_image(row, goal, 'final-' + goal)
    for data, side in [(before, 'base'), (after, 'read')]:
        assert len(data) == int(r[side + '_bytes']), (name, goal, len(data))
        assert sha256(data).hexdigest() == r[side + '_sha256'], (name, goal, side)
    if after != before:
        assert len(after) < len(before)
        if goal == 'Os':
            if name.startswith('differentzp-'):
                balanced = compile_image(row, 'O2', 'final-O2')
            else:
                balanced = (work / 'final-O2' / (name + '.xex')).read_bytes()
            assert compile_image(row, 'O2', 'default', True) == balanced
            stem = work / 'final-Os' / name
            with stem.with_suffix('.mir').open('wb') as out:
                subprocess.run([work / 'new/actionc-emit', '--profile', 'modern', '--backend',
                                'mir6502', *options(row, goal), '--emit-materialized-mir6502',
                                row['source']], stdout=out, check=True)
    print(name, goal, len(before) - len(after), flush=True)
    return after != before


if __name__ == '__main__':
    sources = {r['case']: r for r in matrix + extras + list(cases())}
    rows = list(csv.DictReader((audit / 'images.csv').open()))
    assert len({(r['case'], r['goal']) for r in rows}) == len(rows) == 126
    with ThreadPoolExecutor(3) as pool:
        changed = sum(sum(pool.map(compare, [r for r in rows if r['goal'] == g]))
                      for g in ('O2', 'Os', 'O3'))
    assert changed == 14
