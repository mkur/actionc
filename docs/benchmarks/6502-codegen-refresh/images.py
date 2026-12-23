"""Build the 28 pairs from the release study. Run from the compiler source root."""
import csv
import hashlib
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent


def count(listing):
    spans = spills = doubles = frames = widen = booleans = 0
    for name, lo, hi, body in re.findall(
        r'^; ===== PROC (\S+) \$(\w+)\.\.\$(\w+).*?\n(.*?)^; ===== END PROC ',
        listing, re.M | re.S,
    ):
        if name.startswith('ACTION.RUNTIME.'):
            continue
        spans += int(hi, 16) - int(lo, 16)
        # Keep labels so matches cannot cross a branch target.
        code = '\n'.join(line.split(';')[0].strip() for line in body.splitlines()
                         if line.endswith(':') or re.search(r'; \$[\dA-F]{4}: ', line))
        spills += sum('spill_' in line for line in code.splitlines())
        doubles += len(re.findall(r'^LDA\b.*\n(?=LDA\b)', code, re.M))
        frames += code.count('JSR.A proc_syslib_SArgs')
        widen += len(re.findall(
            r'^STA\.A (spill_\w+)\nLDA #\$00\nSTA\.A (spill_\w+)\nLDA\.A \1\n'
            r'STA\.[ZA] \S+\nLDA\.A \2\nSTA\.[ZA] ', code, re.M))
        booleans += len(re.findall(
            r'^LDA #\$01\nSTA\.[AZ] (\S+)\nJMP\.A \S+\n\w+:\nLDA #\$00\nSTA\.[ZA] \1$', code, re.M))
    assert spans > 0
    return spans, spills, doubles, frames, widen, booleans


def build(spec):
    case, row = spec
    opts = ['--runtime', row['runtime'], '--origin', row['origin']]
    if row['program'] == 'robot':
        opts += ['--module-path', 'samples/mr-robot/practice']
    files = []
    for mode in ('optimized', 'mir6502'):
        base = out / mode / case
        asm, xex = base.with_suffix('.asm'), base.with_suffix('.xex')
        p = subprocess.run(['target/release/actionc', '--mode', mode, *opts, '--listing', asm,
                            '-o', xex, row['source']], capture_output=True)
        if p.returncode:
            if (mode == 'optimized' and row['program'] == 'robot' and
                    b'codegen only supports scalar IF conditions' in p.stdout + p.stderr):
                files += ['', '']
                continue
            raise RuntimeError((case, mode, p.stdout, p.stderr))
        files += [xex.stat().st_size, hashlib.sha256(xex.read_bytes()).hexdigest()]
    print(case, files[0], files[2], flush=True)
    return [case, *files, *count(asm.read_text())]


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Run without -O')
    out = Path(sys.argv[1]).resolve()
    for mode in ('optimized', 'mir6502'):
        (out / mode).mkdir(parents=True)
    os.environ.pop('ACTIONC_MIR6502_PEEPHOLES', None)
    with (HERE.parent / '6502-byte-products/images.csv').open() as f:
        cases = {r['program'] + '-' + r['runtime']: r for r in csv.DictReader(f) if r['tree'] == 'clean'}
    cases['robot-cart'] = dict(cases['robot-standalone'], runtime='cart')
    assert len(cases) == 28
    with ThreadPoolExecutor(3) as pool, (out / 'images.csv').open('w', newline='') as f:
        writer = csv.writer(f, lineterminator='\n')
        writer.writerow('case optimized_bytes optimized_sha256 mir_bytes mir_sha256 proc_bytes '
                        'spill_refs adjacent_lda sargs_sites widen_copy bool_stores'.split())
        writer.writerows(pool.map(build, sorted(cases.items())))
