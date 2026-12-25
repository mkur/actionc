"""Check clean production matrices from 6502-optimization-goals/measure.py."""
import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

work, binary = map(Path, sys.argv[1:])
here = Path(__file__).parent
audit = {(r['case'], r['mode']): r for r in csv.DictReader((here / 'images.csv').open())}
sources = {r['case']: r['source'] for r in csv.DictReader(
    (here.parent / '6502-constant-scaling/images.csv').open())}
sources.update({f'tndbg-{rt}': 'samples/tn/modern/TNDBG.ACT' for rt in ('cart', 'standalone')})
assembled = work / 'assembled'
assembled.mkdir(exist_ok=True)


def rebuild(case, listing, image):
    origin = 0x2c00
    fresh = assembled / (case + '.fresh')
    subprocess.run([binary, '--mode', 'mir6502', '-Os', '--runtime', case.rsplit('-', 1)[1],
                    '--origin', '0x2E00', '-o', fresh, sources[case]], check=True)
    for address, expected in [(origin, image), (origin + 512, fresh.read_bytes())]:
        text = listing.replace('ACTIONC_ORIGIN = $2C00', f'ACTIONC_ORIGIN = ${address:04X}')
        for ending in ('\n', '\r\n'):
            asm = assembled / (case + '.asm')
            obj = asm.with_suffix('.xex')
            asm.write_bytes(text.replace('\n', ending).encode())
            obj.unlink(missing_ok=True)
            subprocess.run([os.environ.get('ACTIONC_MADS', 'mads'), asm, '-s', f'-o:{obj}'], check=True)
            assert obj.read_bytes() == expected, (case, address, repr(ending))
    print('Reassembled', case, flush=True)


def manifest(path):
    return json.loads((path / 'manifest.json').read_text())


def compare(before, after, expect=None):
    rows = []
    for case in sources:
        prev, new = (work / name / case for name in (before, after))
        a, b = manifest(prev), manifest(new)
        assert a['source_identity'] == b['source_identity'], (case, after, 'source')
        assert a['work'] == b['work'], (case, after, 'work')
        changed = expect and case.startswith('tn')
        if not changed:
            for field in ('output_identity', 'output_sizes'):
                assert a[field] == b[field], (case, after, field)
            for ext in ('.xex', '.asm', '.map'):
                assert prev.with_suffix(ext).read_bytes() == new.with_suffix(ext).read_bytes(), (case, after, ext)
        if not expect:
            continue
        baseline = audit[case, 'base']
        result = audit[case, expect if changed else 'base']
        for path, ref in [(prev, baseline), (new, result)]:
            data = path.with_suffix('.xex').read_bytes()
            assert hashlib.sha256(data).hexdigest() == ref['sha256'], (case, path)
        image = new.with_suffix('.xex').read_bytes()
        listing = new.with_suffix('.asm').read_text()
        assert listing.count('JSR.A proc_ACTIONC_OUTLINE_Scale2') == int(result['helper_calls'])
        if changed:
            cell = int(listing.split('global_buffer:\n')[1].split('; $')[1][:4], 16) - 0x2c00 + 6
            assert int.from_bytes(image[cell:cell + 2], 'little') == int(result['buffer'], 16)
            if expect == 'both':
                rebuild(case, listing, image)
        rows.append([case, baseline['xex_bytes'], len(image), result['helper_calls'], result['buffer'],
                     a['output_sizes']['relocations'], b['output_sizes']['relocations'],
                     *(b['work'].get(k, 0) for k in ('materializations', 'emission_invocations',
                                                     'inner_emission_probes', 'outline_trials', 'loop_layout_trials'))])
    print(before, after, len(sources), 'passed', flush=True)
    return rows


rows = compare('base-size', 'three-size', 'both')
compare('base-size', 'one-size')
compare('base-size', 'two-size', 'observable')
for goal in ['omitted', 'balanced', 'speed']:
    compare('base-' + goal, 'three-' + goal)
compare('offbase-size', 'offfinal-size')
with (work / 'qualification.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow('case previous_bytes bytes sites buffer previous_relocations relocations materializations emissions inner_probes outline_trials rotation_trials'.split())
    writer.writerows(rows)
