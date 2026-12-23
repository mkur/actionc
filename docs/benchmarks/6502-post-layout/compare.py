"""Recheck all probes, then run each on its own against the same controls."""
import csv
import os
from pathlib import Path
import sys
from types import SimpleNamespace
from measure import PRIMARY, run


def compare(out, flags):
    args = SimpleNamespace(out=out/'cases', release=out/'base', probe=out/('flags' if flags else 'trials'))
    if flags:
        names = ('release', 'idle', 'flags', 'flags+cursor')
        order = (0, 1, 3, 2)
    else:
        names = ('release', 'idle', 'cursor', 'summaries', 'homes')
        order = (0, 1, 4, 2, 3)
    for key in ('AUDIT_CHECK', 'AUDIT_CURSOR', 'AUDIT_SUMMARIES', 'AUDIT_HOMES'):
        os.environ[key] = '1'
    checks = out / ('flags-checks.csv' if flags else 'checks.csv')
    with checks.open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'kind', 'first', 'second', 'third'])
        for case in PRIMARY:
            run(args, case, 'base', 'ref')
            folder = args.out / case
            messages = (folder/'base-ref0/err').read_text().splitlines()
            diagnostics = []
            for line in messages:
                if line.startswith('audit '):
                    kind, values = line[6:].split(' ', 1)
                    nums = [int(x) for x in values.strip('[]').replace(',', '').split()]
                    writer.writerow([case, kind, *nums, *([''] * (3 - len(nums)))])
                else:
                    diagnostics.append(line)
            assert diagnostics == (folder/'release-ref0/err').read_text().splitlines()
    del os.environ['AUDIT_CHECK']
    if flags:
        assert checks.read_bytes() == (out/'checks.csv').read_bytes()
    with (out/('flags.csv' if flags else 'experiments.csv')).open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'build', 'round', 'wall_s', 'cpu_s', 'rss_mib'])
        for i in range(len(order)+1):
            for case in PRIMARY:
                for offset in order:
                    name = names[(i + offset) % len(order)]
                    args.probe = out / ('flags' if name.startswith('flags') else 'trials')
                    for option in ('cursor', 'summaries', 'homes'):
                        key = 'AUDIT_' + option.upper()
                        os.environ.pop(key, None)
                        if option in name.split('+'):
                            os.environ[key] = '1'
                    mode = 'release' if name == 'release' else 'base'
                    idx = (50 if flags else 10) + len(order)*i + offset
                    row = run(args, case, mode, 'time', idx)
                    row[1:3] = name, i
                    writer.writerow(row)
                    stream.flush()


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons need Python assertions enabled')
    compare(Path(sys.argv[1]).resolve(), '--flags' in sys.argv[2:])
