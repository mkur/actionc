"""Validate release images, work counters and paired CLI timings against the retained build."""
import csv
from hashlib import sha256
import json
from pathlib import Path
import re
from statistics import median
import struct
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-bounded-selection'))
from matrix import inputs, write


def read(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def measurements(work, case, goal, build, control):
    stem = work / build / goal / case
    data = stem.with_suffix('.xex').read_bytes()
    origin, last = struct.unpack_from('<HH', data, 2)
    listing = stem.with_suffix('.asm').read_text()
    before = (work / 'A' / goal / case).with_suffix('.asm').read_text()
    bindings = re.compile(r'^\S+ = \$00[\dA-F]{2}$', re.M)
    assert bindings.findall(listing) == bindings.findall(before)
    counts = json.loads(stem.with_suffix('.json').read_text())
    game = case.startswith('robot-')
    margin = None
    if game:
        offset = re.search(r'global_MACHINE_bitmap = ACTIONC_ORIGIN \+ \$([\dA-F]+)', listing)
        margin = 0x9800 - (origin + int(offset[1], 16) + 128)
        assert margin >= 0
        body = listing.split('===== PROC MACHINE.PublishSlot ')[1].split('; ===== END PROC')[0]
        assert all(op in body for op in ('LDX #$00', 'INX', 'CPX #$08'))
        log = stem.with_suffix('.log').read_text()
        assert re.search(r'^    register-carried-induction-selected: 1$', log, re.M)
    else:
        assert data == (work / 'A' / goal / case).with_suffix('.xex').read_bytes()
        assert listing == before
    keys = ('materializations', 'core_callee_summary_builds', 'core_callee_scope_fallbacks',
            'core_callee_machine_declines', 'core_loop_registers_early', 'core_loop_registers_late',
            'rewrite_analysis_builds', 'emission_invocations', 'inner_emission_probes',
            'loop_layout_trials', 'core_entry_placement', 'parameter_home_trials',
            'cross_call_home_trials', 'inline_trials')
    result = dict(case=case, goal=goal, build=build, sha256=sha256(data).hexdigest(),
                  xex=len(data), delta=len(data) - int(control['xex']), loaded_last=f'${last:04X}',
                  font_margin=margin, **{k: counts.get(k, 0) for k in keys})
    if build == 'A':
        assert result['sha256'] == control['sha256']
        # The control predates the split work counters.
        result.update(core_loop_registers_early=None, core_loop_registers_late=None)
    else:
        assert result['core_loop_registers_early'] == (10 if game else 0)
        assert result['core_loop_registers_late'] == 0
    assert result['core_callee_scope_fallbacks'] == (10 if build == 'A' and game else 0)
    return result, counts


def main(work, output):
    assert __debug__
    output.mkdir(exist_ok=True)
    assert inputs(work) == read(work / 'inputs.csv')
    fixed = read(HERE.parent / '6502-bounded-selection/inputs.csv')
    assert sorted(inputs(work), key=lambda r: r['path']) == sorted(fixed, key=lambda r: r['path'])
    controls = [r for r in read(HERE.parent / '6502-boolean-lowering/images.csv') if r['build'] == 'C']
    rounds = [json.loads(line) for line in (work / 'rounds.jsonl').read_text().splitlines()]
    assert len(controls) == 12 and len(rounds) == 96
    images = []
    for control in controls:
        case, goal = control['case'], control['goal']
        groups = []
        for build in 'AB':
            row, counts = measurements(work, case, goal, build, control)
            if build == 'A':
                baseline = counts
            else:
                changes = {k for k in counts.keys() | baseline.keys() if counts.get(k) != baseline.get(k)}
                allowed = {'core_callee_scope_fallbacks', 'core_callee_machine_declines',
                           'core_loop_registers_early', 'rewrite_analysis_builds', 'branch_carry_accepted',
                           'branch_carry_bytes', 'branch_carry_page', 'branch_sharing_candidates'}
                assert changes <= (allowed if case.startswith('robot-') else set()), changes
            group = [r for r in rounds if (r['case'], r['goal'], r['build']) == (case, goal, build)]
            assert [r['round'] for r in group] == list(range(4))
            assert all(r['sha256'] == row['sha256'] and r['lines'] == int(control['lines']) for r in group)
            times = [r['wall_s'] for r in group[1:]]
            groups.append(times)
            row.update(lines=int(control['lines']), min_s=round(min(times), 3),
                       median_s=round(median(times), 3), max_s=round(max(times), 3),
                       lines_per_s=round(int(control['lines']) / median(times), 1))
            images.append(row)
        savings = [a - b for a, b in zip(*groups)]
        print(case, goal, *(row['median_s'] for row in images[-2:]), row['lines_per_s'],
              'paired seconds saved', *(round(f(savings), 3) for f in (min, median, max)))
    write(output / 'images.csv', images)
    write(output / 'rounds.csv', [{k: v for k, v in r.items() if k != 'sha256'} for r in rounds])
    repeats = []
    for batch, n in [('repeat', 3), ('reverse', 6)]:
        for case, goal, name in [('tn-cart', 'O3', 'cart'), ('tn-standalone', 'O2', 'standalone')]:
            path = work / (batch + name + '.jsonl')
            extra = [json.loads(line) for line in path.read_text().splitlines()]
            assert len(extra) == 2 * (n + 1)
            for build in 'AB':
                ref, = (r for r in images if (r['case'], r['goal'], r['build']) == (case, goal, build))
                group = [r for r in extra if r['build'] == build]
                assert [r['round'] for r in group] == list(range(n + 1))
                assert all(r[k] == ref[k] for r in group for k in ('case', 'goal', 'sha256', 'lines'))
            repeats.extend(dict(batch=batch, **{k: v for k, v in r.items() if k != 'sha256'}) for r in extra)
    write(output / 'repeats.csv', repeats)


if __name__ == '__main__':
    main(Path(sys.argv[1]), Path(sys.argv[2]))
