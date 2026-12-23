"""Time the release change and reassess the source-home experiment independently."""
import csv
import os
from pathlib import Path
import shutil
from statistics import median
import sys
from types import SimpleNamespace

from measure import PRIMARY, run
from run import corpus


def compare(out):
    args = SimpleNamespace(out=out/'cases', release=out/'baseline', probe=out/'trial')
    for case in corpus():
        root = args.out / case
        for file in ('image.xex', 'listing.asm', 'out', 'err'):
            assert (root/'release-ref0'/file).read_bytes() == (root/'base-ref0'/file).read_bytes(), (case, file)
    for name in ('AUDIT_CURSOR', 'AUDIT_SUMMARIES'):
        os.environ.pop(name, None)
    os.environ.update(AUDIT_HOMES='1', AUDIT_CHECK='1')
    # Keep the release comparison outputs intact.
    args.out = out/'checked'
    for case in PRIMARY:
        root = args.out / case
        shutil.copytree(out/'cases'/case/'release-ref0', root/'release-ref0', dirs_exist_ok=True)
        run(args, case, 'base', 'ref')
        messages = (root/'base-ref0/err').read_text().splitlines()
        hits, = [line for line in messages if line.startswith('audit home_hits ')]
        print(case, hits)
        assert [x for x in messages if not x.startswith('audit ')] == (root/'release-ref0/err').read_text().splitlines()
    del os.environ['AUDIT_CHECK']
    args.out = out/'cases'
    builds = ('baseline', 'current', 'idle', 'homes')
    with (out/'production.csv').open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'build', 'round', 'wall_s', 'cpu_s', 'rss_mib'])
        for i in range(5):
            for case in PRIMARY:
                for offset in (0, 1, 3, 2):
                    name = builds[(i + offset) % 4]
                    if name == 'homes':
                        os.environ['AUDIT_HOMES'] = '1'
                    else:
                        os.environ.pop('AUDIT_HOMES', None)
                    args.probe = out/('current' if name == 'current' else 'trial')
                    mode = 'release' if name == 'baseline' else 'base'
                    row = run(args, case, mode, 'time', 4*i + offset)
                    row[1:3] = name, i
                    writer.writerow(row)
                    stream.flush()


def report(path):
    with path.open() as stream:
        rows = list(csv.DictReader(stream))
    for case in PRIMARY:
        for before, after in [('baseline', 'current'), ('idle', 'homes')]:
            def times(build):
                selected = [r for r in rows if r['case'] == case and r['build'] == build]
                assert [int(r['round']) for r in selected] == list(range(5))
                return [float(r['wall_s']) for r in selected[1:]]
            a, b = times(before), times(after)
            delta = [x-y for x, y in zip(a, b)]
            print(case, before, after, 'medians', median(a), median(b),
                  'paired ms', round(1000*median(delta), 1),
                  'percent', round(100*median(d/x for d, x in zip(delta, a)), 2))


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons need Python assertions enabled')
    path = Path(sys.argv[1]).resolve()
    if path.is_dir():
        compare(path)
        path = path/'production.csv'
    report(path)
