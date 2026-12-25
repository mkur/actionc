"""Cross-check the linked images and collect the TN census and VM results."""
import csv
import re
from pathlib import Path

cases = ['tn-cart', 'tn-standalone', 'tndbg-cart', 'tndbg-standalone']
images = {(r['case'], r['mode']): r for r in csv.DictReader(Path('images.csv').open())}
controls = {r['case']: r for r in csv.DictReader(
    Path('src/docs/benchmarks/6502-optimization-goals/images.csv').open())}
assert len(images) == 76 and len(controls) == 32
for case, control in controls.items():
    base = images[case, 'base']
    both = images[case, 'both']
    if case in cases:
        assert base['sha256'] == control['size_sha256']
        assert int(base['xex_bytes']) - int(both['xex_bytes']) == 66
        assert int(base['buffer'], 16) - int(both['buffer'], 16) == 66
        assert int(both['helper_calls']) - int(base['helper_calls']) == 6
    else:
        assert base['sha256'] == both['sha256']


def sites(case, mode):
    rows = csv.reader((Path(mode) / (case + '.log')).read_text().splitlines())
    return [r[3:] for r in rows if r[:3] == ['site', 'v', 'AC']]


with Path('sites.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow('case routine abi block op pre_outline_pc prior later tail both'.split())
    for case in cases:
        base, both = sites(case, 'base'), sites(case, 'both')
        assert len(base) == len(both) == int(images[case, 'base']['helper_calls']) + 8
        for a, b in zip(base, both):
            assert a[:-1] == b[:-1] and a[-2] == 'true'
            if a[-1] == 'false':
                writer.writerow([case, *a[:-2], b[-1]])


with Path('timings.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow('case mode xex_bytes init_panels_64 swap_win copy_256 copy_512'.split())
    for mode in ['base', 'observable', 'later', 'both', 'ceiling']:
        log = Path(mode + '.vm.log').read_text()
        assert 'test result: ok. 1 passed' in log
        rows = list(re.finditer(r'^(TN(?:DBG)?)\.ACT (ActionCart|Standalone) Size (\d+) bytes$', log, re.M))
        assert len(rows) == 4
        for match in rows:
            source, runtime, size = match.groups()
            case = source.lower() + ('-cart' if runtime == 'ActionCart' else '-standalone')
            assert images[case, mode]['xex_bytes'] == size
            chunk = log[match.end():].splitlines()
            assert 'TN InitPanels 64 files' in chunk[1] and chunk[2] == chunk[3]
            assert 'SwapWin' in chunk[2] and all('Copy' in line for line in chunk[4:6])
            writer.writerow([case, mode, size, chunk[1].split()[-2],
                             *[chunk[k].split()[-1] for k in (2, 4, 5)]])
