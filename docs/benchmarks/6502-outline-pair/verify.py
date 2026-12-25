"""Reassemble the changed TN images and independently compile the second origin."""
from concurrent.futures import ThreadPoolExecutor
import os
import subprocess
from run import cases, compiler, work


def check(job):
    row, mode = job
    case = row['case']
    src = work / mode / case
    out = work / 'assembled' / f'{mode}-{case}'
    out.parent.mkdir(exist_ok=True)
    env = dict(os.environ, PAIR_AUDIT=mode)
    text = src.with_suffix('.asm').read_text()
    assert text.count('ACTIONC_ORIGIN = $2C00') == 1
    fresh = out.with_suffix('.fresh')
    with out.with_suffix('.log').open('wb') as log:
        subprocess.run([compiler, '--mode', 'mir6502', '--runtime', case.rsplit('-', 1)[1],
                        '--origin', '0x2E00', '-Os', '-o', fresh, row['source']],
                       env=env, stderr=log, check=True)
    for origin, expected in [('2C00', src.with_suffix('.xex')), ('2E00', fresh)]:
        listing = text.replace('ACTIONC_ORIGIN = $2C00', f'ACTIONC_ORIGIN = ${origin}')
        for ending in ('\n', '\r\n'):
            asm, obj = out.with_suffix('.asm'), out.with_suffix('.xex')
            asm.write_bytes(listing.replace('\n', ending).encode())
            obj.unlink(missing_ok=True)
            subprocess.run([os.environ.get('ACTIONC_MADS', 'mads'), asm, '-s', f'-o:{obj}'], check=True)
            assert obj.read_bytes() == expected.read_bytes(), (case, mode, origin, repr(ending))
    print(case, mode, 'passed', flush=True)


with ThreadPoolExecutor(4) as pool:
    list(pool.map(check, [(r, m) for r in cases if r['case'].startswith('tn')
                          for m in ['second', 'small', 'pairs', 'scale', 'all']]))
