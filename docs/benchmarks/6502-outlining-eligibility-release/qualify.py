"""Validate the release matrices and write the three comparison tables."""
import csv
from hashlib import sha256
import json
from pathlib import Path
import re
import sys

root = Path(sys.argv[1]).resolve()
here = Path('docs/benchmarks/6502-outlining-eligibility-release')
references = list(csv.DictReader((here.parent / '6502-generalized-outlining/images.csv').open()))
cases = {r['case']: r for r in references}
assert len(cases) == 32


def buffer(case, image, asm):
    # The TN startup data initializes a pointer to the copy arena.
    if not case.startswith(('tn-', 'tndbg-')):
        return ''
    address = int(asm.split('global_buffer:\n')[1].split('; $')[1][:4], 16)
    at = address - 0x2C00 + 6
    return f"{int.from_bytes(image[at:at+2], 'little'):04X}"


def abi(stem, xex):
    text = stem.with_suffix('.map').read_text()
    assert xex[-6:-2] == bytes.fromhex('e202e302'), stem.name
    address = int.from_bytes(xex[-2:], 'little')
    routines = re.findall(r'^\$([0-9A-F]{4}) (.+)$', text, re.M)
    entry = [name for addr, name in routines if int(addr, 16) == address]
    assert entry, (stem.name, address)
    signatures = re.findall(r'^signature \$([0-9A-F]{4}) (.+?) (kind=.+)$', text, re.M)
    assert signatures
    for addr, name, _ in signatures:
        assert (addr, name) in routines, (stem.name, addr, name)
    return entry, [(name, fields) for _, name, fields in signatures]


def data(stem):
    return json.loads((stem / 'manifest.json').read_text())


def same(case, label):
    a, b = [root / f'{side}-{label}' / case for side in ('base', 'final')]
    success = a.with_suffix('.xex').exists()
    assert success or label == 'plain'
    assert success == b.with_suffix('.xex').exists()
    assert data(a)['work'] == data(b)['work'], (case, label)
    for ext in (('.map', '.xex', '.asm') if success else ('.map', '.err', '.trace-err')):
        assert a.with_suffix(ext).read_bytes() == b.with_suffix(ext).read_bytes(), (case, label, ext)
    return success


def read(case, version):
    stem = root / (version + '-Os') / case
    xex = stem.with_suffix('.xex').read_bytes()
    info = data(stem)
    sizes = info['output_sizes']
    assert sizes['load_file_bytes'] == len(xex)
    text = stem.with_suffix('.asm').read_bytes().decode().replace('\r\n', '\n')

    def describe(asm):
        asm = asm.replace('\r\n', '\n')
        calls = re.findall(r'^ +JSR\.A (proc_ACTIONC_OUTLINE_\w+)', asm, re.M)
        old = [c for c in calls if '_Scale2' in c or '_Copy' in c]
        return [buffer(case, xex, asm), len(set(old)), len(old)]

    details = describe(text)
    assert details == describe(text.replace('\n', '\r\n'))
    return [len(xex), sha256(xex).hexdigest(), sizes['relocations'], *details], info['work']


def save(name, header, rows):
    with (root / name).open('w', newline='') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(header)
        writer.writerows(rows)


stages = ['one', 'two', 'three', 'four', 'scalar']
tracked = ['materializations', 'emission_invocations', 'inner_emission_probes', 'outline_trials',
           'loop_layout_trials', 'pipeline_attempts', 'late_cleanup_preservation_replays']
images, decisions, counters = [], [], []
plain = 0
for case, ref in sorted(cases.items()):
    for goal in ['default', 'O2', 'O3', 'off']:
        assert same(case, goal)
    plain += same(case, 'plain')
    base, final = [root / (side + '-Os') / case for side in ('base', 'final')]
    assert abi(base, base.with_suffix('.xex').read_bytes()) == abi(final, final.with_suffix('.xex').read_bytes()), case
    old, before = read(case, 'base')
    new, after = read(case, 'final')
    assert old[1] == ref['final_sha256']
    assert old[0] >= new[0] and new[-2:] == old[-2:], (case, old, new)
    assert after.get('outline_trials', 0) <= 1
    assert before['materializations'] == after['materializations']
    counts = [read(case, tag)[0][0] for tag in stages]
    if old[0] == new[0]:
        assert old[1] == new[1], case
    images.append([case, ref['origin'], *old, *new, old[0] - new[0], *counts])
    counters.append([case, *(work.get(k, 0) for work in (before, after) for k in tracked)])
    details = json.loads((root / (case + '.json')).read_text())
    evidence = details.get('outline-sharing', {})
    trial = details.get('goal-comparison', {})
    assert bool(trial) == bool(after.get('outline_trials')), case
    if trial:
        assert trial['before_end'] >= trial['after_end'] and trial['image_delta'] < 0, case
        assert trial.get('reason') == 'applied', (case, trial)
    groups = evidence.get('groups', [])
    selected = []
    for form in ('Tail', 'Leaf', 'Call'):
        family = [g for g in groups if g['label'].startswith(f'ACTIONC.OUTLINE.{form}.')]
        selected.extend([len(family), sum(g['redirects'] for g in family),
                         sum(g['estimated_saving'] for g in family)])
    decisions.append([case, evidence.get('closed'), evidence.get('operations'),
                      *evidence.get('windows', [0]*3), *evidence.get('unprofitable', [0]*3),
                      evidence.get('unsupported_owners'), evidence.get('stack_observed'),
                      evidence.get('missing_witness'), evidence.get('conflicts'), *selected,
                      evidence.get('estimated_saving'), -trial.get('image_delta', 0),
                      trial.get('before_end'), trial.get('after_end'), trial.get('reason', 'no trial')])
assert plain == 6
fields = 'bytes sha256 relocations buffer address_bodies address_sites'.split()
save('images.csv', ['case', 'origin'] + [s+'_'+k for s in ('base', 'final') for k in fields]
     + ['saved'] + stages, images)
save('work.csv', ['case'] + [s+'_'+k for s in ('base', 'final') for k in tracked], counters)
save('selection.csv', 'case closed operations tail_windows leaf_windows call_windows '
     'unprofitable_tails unprofitable_leaves unprofitable_calls unsupported_owners '
     'stack_observed missing_witness conflicts tails jumps tail_estimate leaves '
     'leaf_calls leaf_estimate prefixes prefix_calls prefix_estimate '
     'total_estimate linked_saving input_end occupied_end decision'.split(), decisions)
print('Verified', len(cases), 'pairs per configuration, including', plain, 'plain successes.')
