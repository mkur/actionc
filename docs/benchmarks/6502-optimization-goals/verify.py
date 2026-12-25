"""Check controls and rebuild each changed listing with MADS. Run from repository root."""
import csv
import json
import os
from pathlib import Path
import subprocess
import sys

work, binary = map(Path, sys.argv[1:])
here = Path(__file__).parent
sources = {r['case']: r['source'] for r in csv.DictReader(
    (here.parent / '6502-constant-scaling/images.csv').open())}
sources.update({f'tndbg-{rt}': 'samples/tn/modern/TNDBG.ACT' for rt in ('cart', 'standalone')})
assembled = work / 'assembled'
assembled.mkdir(exist_ok=True)


def reassemble(case, origin):
    listing = (work / 'size' / (case+'.asm')).read_text()
    assert 'ACTIONC.OUTLINE.Scale2' in listing
    for new in (origin, origin + 512):
        expected = work / 'size' / (case + '.xex')
        if new != origin:
            expected = assembled / (case + '.fresh')
            subprocess.run([binary, '--mode', 'mir6502', '-Os', '--runtime', case.rsplit('-', 1)[1],
                            '--origin', hex(new), '-o', expected, sources[case]], check=True)
        text = listing.replace(f'ACTIONC_ORIGIN = ${origin:04X}', f'ACTIONC_ORIGIN = ${new:04X}')
        for ending in ('\n', '\r\n'):
            asm = assembled / (case + '.asm')
            obj = asm.with_suffix('.xex')
            asm.write_bytes(text.replace('\n', ending).encode())
            obj.unlink(missing_ok=True)
            subprocess.run([os.environ.get('ACTIONC_MADS', 'mads'), asm, '-s', f'-o:{obj}'], check=True)
            assert obj.read_bytes() == expected.read_bytes(), (case, new, repr(ending))
    print('Reassembled', case, flush=True)


goals = ['control', 'inline-only', 'size', 'speed', 'omitted', 'balanced', 'short']
data = {g: {r['case']: r for r in csv.DictReader((work / g / 'images.csv').open())} for g in goals}
rows = []
for case in sources:
    images = {g: data[g][case] for g in goals}
    manifests = {g: json.loads((work / g / case / 'manifest.json').read_text()) for g in goals}
    base = images['control']
    for g in ('omitted', 'short', 'balanced'):
        for field in ('work', 'output_identity', 'output_sizes'):
            assert manifests[g][field] == manifests['control'][field], (case, field, g)
        for ext in ('.xex', '.asm', '.map'):
            assert (work / g / (case + ext)).read_bytes() == (work / 'control' / (case + ext)).read_bytes()
    size = images['size']
    assert images['inline-only']['sha256'] == base['sha256']
    trials = int(size['outline_trials'])
    assert trials <= 1 and int(size['emissions']) - int(images['inline-only']['emissions']) == trials
    assert int(size['bytes']) <= int(base['bytes'])
    if size['sha256'] != base['sha256']:
        assert trials and int(size['bytes']) < int(base['bytes'])
        reassemble(case, int(size['origin'], 16))
    rows.append([case, base['origin'], base['bytes'], images['inline-only']['bytes'], size['bytes'],
                 images['speed']['bytes'], base['sha256'], size['sha256'], images['speed']['sha256'],
                 *(manifests[g]['output_sizes']['relocations'] for g in ('control', 'size', 'speed')),
                 trials, *(images[g][k] for g in ('control', 'size', 'speed')
                           for k in ('inline_trials', 'materializations', 'emissions', 'seconds'))])
with (work / 'images.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow('case origin control size_inline_only size speed control_sha256 size_sha256 speed_sha256 control_relocations size_relocations speed_relocations outline_trials'.split()
                    + [g+'_'+k for g in ('control', 'size', 'speed')
                       for k in ('inline_trials', 'materializations', 'emissions', 'seconds')])
    writer.writerows(rows)
print('Verified', len(rows), 'cases')
