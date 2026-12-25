"""Reassemble the changed production listings at two origins from LF and CRLF."""
import csv
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(sys.argv[1])
here = Path(__file__).parent
rows = list(csv.DictReader((here.parent / '6502-constant-scaling/images.csv').open()))
for runtime in ('cart', 'standalone'):
    rows.append(dict(case=f'tndbg-{runtime}', source='samples/tn/modern/TNDBG.ACT', origin='0x2C00'))


def move(data, old, new):
    text = data.decode().replace('\r\n', '\n')
    marker = f'ACTIONC_ORIGIN = ${old:04X}\n'
    assert text.count(marker) == 1
    return text.replace(marker, f'ACTIONC_ORIGIN = ${new:04X}\n')


with tempfile.TemporaryDirectory() as work:
    asm, built, linked = (Path(work) / name for name in ('input.asm', 'mads.xex', 'other.xex'))
    changed = 0
    for row in rows:
        case = row['case']
        expected = (root / 'final-Os' / (case + '.xex')).read_bytes()
        if expected == (root / 'base-Os' / (case + '.xex')).read_bytes():
            continue
        changed += 1
        src = (root / 'final-Os' / (case + '.asm')).read_text().replace('\r\n', '\n')
        base = int(row['origin'], 16)
        for origin in (base, base + 512):
            if origin != base:
                args = ['--module-path', 'samples/mr-robot/practice'] if case.startswith('robot-') else []
                subprocess.run([root / 'final/actionc', '--mode', 'mir6502', '-Os', '--runtime',
                                case.rsplit('-', 1)[1], '--origin', hex(origin), *args, '-o', linked,
                                row['source']], check=True)
                expected = linked.read_bytes()
            for eol in ('\n', '\r\n'):
                relocated = move(src.replace('\n', eol).encode(), base, origin)
                asm.write_bytes(relocated.replace('\n', eol).encode())
                built.unlink(missing_ok=True)
                subprocess.run(['mads', asm, '-s', '-o:' + str(built)], check=True)
                assert built.read_bytes() == expected, (case, origin, repr(eol))
            print(case, hex(origin), 'LF and CRLF', flush=True)
    assert changed > 0
    print(changed, "changed images checked")
