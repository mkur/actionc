"""Compare release build outputs and measured TN runs in the qualification directory."""
from collections import Counter
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
audit = here.parent / '6502-outline-pair'


def rows(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


cases = {r['case']: r for r in rows(audit / 'images.csv')}
trials = {(r['case'], r['mode']): r for r in rows(audit / 'timings.csv')}


def write(path, fields, data):
    with path.open('w', newline='') as stream:
        table = csv.writer(stream, lineterminator='\n')
        table.writerow(fields.split())
        table.writerows(data)


def compare(work, control, candidate, mode=None):
    results = []
    for case, row in cases.items():
        previous, current = (work / name / case for name in [control, candidate])
        a, b = [json.loads((path / 'manifest.json').read_text()) for path in [previous, current]]
        for key in ['source_identity', 'work']:
            assert a[key] == b[key], (case, candidate, key)
        if control == 'base-plain' and previous.with_suffix('.err').exists():
            assert a['status'] == b['status'] == 'compilation-failed'
            assert a['output_identity'] is None and b['output_identity'] is None
            assert not b['work'].get('outline_trials', 0)
            for ext in ['.err', '.trace-err', '.map']:
                assert previous.with_suffix(ext).read_bytes() == current.with_suffix(ext).read_bytes(), (case, ext)
            continue
        if control in ('base-off', 'base-plain'):
            assert not b['work'].get('outline_trials', 0)
        if (case, mode) not in trials:
            for ext in ['.xex', '.asm', '.map']:
                assert previous.with_suffix(ext).read_bytes() == current.with_suffix(ext).read_bytes(), (case, candidate, ext)
            for key in ['output_identity', 'output_sizes']:
                assert a[key] == b[key], (case, candidate, key)
        if not mode:
            continue
        image = current.with_suffix('.xex').read_bytes()
        digest = hashlib.sha256(image).hexdigest()
        listing = current.with_suffix('.asm').read_text().replace('\r\n', '\n')
        groups = Counter(re.findall(r'^ +JSR\.A (proc_ACTIONC_OUTLINE_\w+)', listing, re.M))
        buf = ''
        if (case, mode) in trials:
            ref = trials[case, mode]
            assert digest == ref['sha256'], (case, mode)
            assert sorted(groups.values()) == sorted(int(t.split('=')[1]) for t in ref['calls'].split('+'))
            address = int(listing.split('global_buffer:\n')[1].split('; $')[1][:4], 16)
            offset = address - 0x2c00 + 6
            buf = f'{int.from_bytes(image[offset:offset+2], "little"):04X}'
            assert buf == ref['buffer']
        if mode == 'all':
            assert digest == row['all_sha256'], case
        results.append([case, row['previous_bytes'], len(image), len(groups), sum(groups.values()), buf,
                        a['output_sizes']['relocations'], b['output_sizes']['relocations'],
                        *(b['work'].get(k, 0) for k in ['materializations', 'emission_invocations',
                                                       'inner_emission_probes', 'outline_trials', 'loop_layout_trials']),
                        digest])
    print(control, candidate, len(cases), 'matched', flush=True)
    return results


def rebuild(work):
    out = work / 'assembled'
    out.mkdir(exist_ok=True)
    for case in cases:
        if (case, 'all') not in trials:
            continue
        program, runtime = case.split('-')
        stem = work / 'final-size' / case
        listing = stem.with_suffix('.asm').read_text().replace('\r\n', '\n')
        fresh = out / (case + '.fresh')
        subprocess.run([work / 'final-target/release/actionc', '--mode', 'mir6502', '-Os',
                        '--runtime', runtime, '--origin', '0x2E00', '-o', fresh,
                        f'samples/tn/modern/{program.upper()}.ACT'], cwd=work/'final', check=True)
        for origin, obj in [(0x2c00, stem.with_suffix('.xex')), (0x2e00, fresh)]:
            source = listing.replace('ACTIONC_ORIGIN = $2C00', f'ACTIONC_ORIGIN = ${origin:04X}')
            for ending in ['\n', '\r\n']:
                asm = out / (case + '.asm')
                binary = asm.with_suffix('.xex')
                asm.write_bytes(source.replace('\n', ending).encode())
                binary.unlink(missing_ok=True)
                subprocess.run([os.environ.get('ACTIONC_MADS', 'mads'), asm, '-s', f'-o:{binary}'], check=True)
                assert binary.read_bytes() == obj.read_bytes(), (case, origin, repr(ending))
        print(case, 'reassembled at two origins with both line endings', flush=True)


def timings(work):
    log = (work / 'tn-peak.log').read_text().replace('\r\n', '\n')
    assert 'test result: ok. 1 passed' in log
    fields = 'bytes init_panels_64 swap copy_256 copy_512 peak_stack'.split()
    data = []
    runs = re.split(r'^(TN(?:DBG)?)\.ACT (ActionCart|Standalone) (Balanced|Size) (\d+) bytes$', log, flags=re.M)
    for i in range(1, len(runs), 5):
        program, runtime, goal, size, details = runs[i:i+5]
        if goal != 'Size':
            continue
        case = program.lower() + ('-cart' if runtime == 'ActionCart' else '-standalone')
        init, = re.findall(r'InitPanels 64 files (\d+) cycles', details)
        peak, = re.findall(r'peak stack (\d+) bytes', details)
        swap, repeat = re.findall(r'SwapWin (\d+)', details)
        small, large = re.findall(r'Copy (\d+)', details)
        assert swap == repeat
        actual = [size, init, swap, small, large, peak]
        assert actual == [trials[case, 'all'][key] for key in fields], case
        data.append([case, *actual])
    assert len({r[0] for r in data}) == 4
    write(work / 'timings.csv', 'case ' + ' '.join(fields), sorted(data))


def sizes(work):
    assert len(cases) == 32
    for name in ['one', 'two']:
        compare(work, 'base-size', name + '-size')
    indexed = compare(work, 'base-size', 'three-size', 'scale')
    final = compare(work, 'base-size', 'final-size', 'all')
    write(work / 'qualification.csv',
          'case previous_bytes indexed_bytes bytes helpers sites buffer previous_relocations relocations '
          'materializations emissions inner_probes outline_trials rotation_trials sha256',
          [[*b[:2], a[2], *b[2:]] for a, b in zip(indexed, final, strict=True)])


if __name__ == '__main__':
    work = Path(sys.argv[1]).resolve()
    sizes(work)
    timings(work)
    for goal in ['omitted', 'balanced', 'speed', 'off', 'plain']:
        compare(work, 'base-' + goal, 'final-' + goal)
    rebuild(work)
