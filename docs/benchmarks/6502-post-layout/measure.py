"""Run from the measured source root. Keep the equality and timing data separate."""
import csv
import hashlib
import os
from pathlib import Path
import sys
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-emission-study'))
from run import PRIMARY, digest, run


def measure(out):
    args = SimpleNamespace(out=out/'cases', release=out/'base', probe=out/'timed')
    source = ''.join(f'{p} {digest(p)}\n' for p in sorted(Path('src').rglob('*.rs')))
    print('Rust sources', hashlib.sha256(source.encode()).hexdigest())
    os.environ['PROFILE_EQUALITY'] = '1'
    for case in PRIMARY:
        os.environ['PROFILE_PATH'] = str(out/f'{case}-equality.json')
        run(args, case, 'base', 'ref')
        ref = args.out/case/'release-ref0'
        print(case, digest(ref/'image.xex'), digest(ref/'listing.asm'))
        assert (ref/'err').read_bytes() == (args.out/case/'base-ref0/err').read_bytes()
    del os.environ['PROFILE_EQUALITY']
    with (out/'timing.csv').open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'build', 'round', 'wall_s', 'cpu_s', 'rss_mib'])
        for i in range(7):
            for case in PRIMARY:
                os.environ['PROFILE_PATH'] = str(out/f'{case}-{i}.json')
                for mode in (('base', 'release') if i % 2 else ('release', 'base')):
                    row = run(args, case, mode, 'time', i)
                    row[1] = 'profile' if mode == 'base' else 'release'
                    writer.writerow(row)
                    stream.flush()


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons need Python assertions enabled')
    measure(Path(sys.argv[1]).resolve())
