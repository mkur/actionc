"""Check released artifacts against the historical census. Run from the repository root."""
import csv
from hashlib import sha256
import json
from pathlib import Path
import re
import runpy
import sys

work = Path(sys.argv[1]).resolve()
audit = Path(__file__).parent.parent / '6502-direct-zp-homes'
# Reuse the audit's actual copy definition, XEX buffer decoder and case inventory.
census = runpy.run_path(str(audit / 'measure.py'))
rows = census['rows']
expected = {r['case']: r for r in rows(audit / 'images.csv')}
sites = rows(audit / 'sites.csv')
goals = ('default', 'O2', 'O3', 'Os')
tracked = ('materializations', 'emission_invocations', 'inner_emission_probes', 'outline_trials',
           'loop_layout_trials', 'pipeline_attempts', 'rewrite_analysis_builds',
           'source_storage_inventory_builds', 'late_cleanup_preservation_replays')
images, counters = [], []


def identity(data):
    h = 0xcbf29ce484222325
    for byte in data:
        h = ((h ^ byte) * 0x100000001b3) & 0xffffffffffffffff
    return f'{h:016x}'


def listing(case, data, text):
    text = text.replace('\r\n', '\n')
    calls = re.findall(r'^ +JSR\.A (proc_ACTIONC_OUTLINE_\w+)', text, re.M)
    retry = re.findall(r'^ +(\S+) loc_Range_1 +;', text, re.M)
    return list(census['windows'](text)), census['buffer'](case, data, text), calls, retry


def manifest(path):
    return json.loads((path / 'manifest.json').read_text())


def check(case, goal, side):
    stem = work / f'{side}-{goal}' / case
    image = stem.with_suffix('.xex').read_bytes()
    text = stem.with_suffix('.asm').read_text().replace('\r\n', '\n')
    info = manifest(stem)
    sizes = info['output_sizes']
    assert len(image) == sizes['load_file_bytes'] and identity(image) == info['output_identity']
    facts = listing(case, image, text)
    assert facts == listing(case, image, text.replace('\n', '\r\n'))
    copies, buf, calls, retry = facts
    if case.startswith(('tn-', 'tndbg-')):
        assert retry == (['JMP.A'] if side == 'base' else ['BEQ']), (case, goal, side)
    digest = sha256(image).hexdigest()
    if goal == 'Os':
        mode = 'base' if side == 'base' else 'edge'
        assert digest == (census['qualified'][case] if side == 'base' else expected[case]['edge_sha256'])
        assert buf == expected[case][mode + '_buffer']
        assert copies == [tuple(s[k] for k in ('procedure', 'pc', 'home', 'scratch', 'source'))
                          for s in sites if s['case'] == case and s['mode'] == mode]
    if goal == 'O2':
        baseline = work / f'{side}-default' / case
        assert manifest(baseline)['work'] == info['work']
        for ext in ('.xex', '.asm', '.map'):
            assert stem.with_suffix(ext).read_bytes() == baseline.with_suffix(ext).read_bytes()
    counters.append([case, goal, side, *(info['work'].get(k, 0) for k in tracked)])
    return [len(image), digest, sizes['relocations'], len(copies), buf], calls, info['work']


for row in sorted(census['cases'], key=lambda r: r['case']):
    case = row['case']
    ref = expected[case]
    saved = int(ref['base']) - int(ref['edge'])
    for goal in goals:
        a, old_calls, x = check(case, goal, 'base')
        b, new_calls, y = check(case, goal, 'final')
        assert a[0] - b[0] == saved and (a[1] == b[1]) == (saved == 0), (case, goal)
        assert old_calls == new_calls
        assert {k for k in x.keys() | y.keys() if x.get(k) != y.get(k)} <= set(tracked[1:])
        if not saved:
            for ext in ('.asm', '.map'):
                assert (work / f'base-{goal}' / (case + ext)).read_bytes() == (
                    work / f'final-{goal}' / (case + ext)).read_bytes()
        images.append([case, row['origin'], goal, *a, *b, saved, len(set(old_calls)), len(old_calls)])

    for label in ('off', 'call', 'promote', 'plain'):
        a, b = [work / f'{name}-{label}' / case for name in ('base', 'final')]
        success = a.with_suffix('.xex').exists()
        assert success or label == 'plain'
        assert success == b.with_suffix('.xex').exists()
        assert manifest(a)['work'] == manifest(b)['work']
        for ext in (('.map', '.xex', '.asm') if success else ('.map', '.err', '.trace-err')):
            assert a.with_suffix(ext).read_bytes() == b.with_suffix(ext).read_bytes(), (case, label, ext)

assert len(images) == 128 and len(list((work / 'base-plain').glob('*.err'))) == 26
fields = 'bytes sha256 relocations copies buffer'.split()
census['write']('images.csv', 'case origin goal ' + ' '.join(
    side + '_' + k for side in ('base', 'final') for k in fields) + ' saved helpers calls', images)
census['write']('work.csv', 'case goal side ' + ' '.join(tracked), counters)
print('Verified all goals, disabled configurations, copy sites, buffer locations and helper calls.')

for case in ('allocate-cart', 'robot-cart', 'robot-standalone'):
    for side in ('base', 'final'):
        path = work / f'{side}-{case}-details'
        small = manifest(work / f'{side}-Os' / case)
        full = manifest(path)
        assert full['status'] == 'complete'
        for key in ('output_identity', 'output_sizes', 'work'):
            assert small[key] == full[key]
        parents, selections = {}, []
        with (path / 'events.jsonl').open() as events:
            for event in map(json.loads, events):
                data = event['data']
                if event['kind'] == 'attempt-start':
                    parents[event['attempt']] = data
                if event['kind'] == 'selection' and data['stage'] == 'pointer_retention':
                    parent = parents[event['attempt']]['parent']
                    selections.append((parents[parent]['stage'] if parent else 'root',
                                       data['accepted_routines']))
        assert event['kind'] == 'final-artifact-selection'
        assert data['snapshot'] == full['final_snapshot']
        snapshot = path / f"snapshot-{data['snapshot']:06d}.mir"
        mir = snapshot.read_text().replace('\r\n', '\n')
        if case.startswith('robot-'):
            slot = '$AC' if side == 'base' else '$A1'
            assert f'load_indirect (zp{slot}),y+0' in mir and f'load (fixed_zp {slot}),y' in mir
        else:
            assert mir.count('load_indirect (zp$E0),y+') == (2 if side == 'base' else 6)
        print(case, side, selections)
