"""Validate release products against the retained compiler and summarize evidence."""
from hashlib import sha256
import csv
import json
from pathlib import Path
import re
from statistics import median
import struct
import sys

from repeats import pairs

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-bounded-selection'))
from matrix import inputs, write


def read(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def decisions(work, out):
    groups, paths, routes = [], [], []
    for build in 'ABC':
        traces = records(work / (build+'-decisions.jsonl'))
        assert len(traces) == (2 if build == 'A' else 6)
        for trace in traces:
            case, goal = trace['case'], trace['goal']
            current = None
            for event in trace['events']:
                d, kind = event['data'], event['kind']
                if kind == "inline-byte-product-site":
                    continue
                if kind == 'inline-growth-estimate':
                    assert current is None
                    current = dict(build=build, case=case, goal=goal, attempt=event['attempt'],
                                   caller=d['caller'], callee=d['callee'])
                    row = dict(**current, sites=d['sites'], estimate=d['estimated_growth_bytes'],
                               form='value', caller_delta=None)
                    continue
                assert event['attempt'] == current['attempt']
                if kind == 'goal-comparison':
                    row.update(image_delta=d['image_delta'], before_end=d['before_end'],
                               after_end=d['after_end'], charge=d['proposed_charge'],
                               committed=d['committed_charge'], timing=d['timing'])
                    continue
                assert (d['caller'],d['callee']) == (current['caller'],current['callee'])
                if kind == 'inline-expansion':
                    row['form'] = d['form']
                    for route in d['routes'] or []:
                        blocker = route.get('blocker') or {}
                        routes.append(dict(**current, block=route['block'], op=route['op'],
                                           byte=route['byte'], target=route['target'],
                                           slot=route['slot'], write=route['write'],
                                           reason=blocker.get('reason'), stopped_in=blocker.get('routine'),
                                           stopped_block=blocker.get('block'), stopped_op=blocker.get('op')))
                elif kind == 'inline-layout':
                    row['caller_delta'] = d['caller_after'] - d['caller_before']
                elif kind == 'inline-path-cost':
                    assert d['old_min'] - d['new_max'] - d['penalty'] == d['saved']
                    paths.append({**current, **d})
                elif kind == 'inline-selection':
                    assert d['growth_bytes'] == row['charge']
                    if build != 'A':
                        assert row['charge'] == max(0, row['caller_delta'], row['image_delta'])
                        assert row['form'] == ('value' if current['caller'] == 30 else 'boolean')
                    groups.append(dict(**row, outcome=d['outcome']))
                    current = None
                else:
                    raise ValueError(event)
            assert current is None
    assert len(groups) == 42 and len(routes) == 48
    write(out / 'decisions.csv', groups)
    write(out / 'costs.csv', paths)
    write(out / 'routes.csv', routes)


def image(work, control, build):
    case, goal = control['case'], control['goal']
    stem = work / build / goal / case
    original = work / 'A' / goal / case
    listing = stem.with_suffix('.asm').read_text()
    assert listing == original.with_suffix('.asm').read_text()
    data = stem.with_suffix('.xex').read_bytes()
    origin, last = struct.unpack_from('<HH', data, 2)
    digest = sha256(data).hexdigest()
    assert digest == control['sha256']
    stats = json.loads(stem.with_suffix('.json').read_text())
    baseline = json.loads(original.with_suffix('.json').read_text())
    changes = {k for k in stats.keys() | baseline.keys() if stats.get(k) != baseline.get(k)}
    margin = None
    if case.startswith('robot-'):
        assert changes <= {'prefix_executions', 'prefix_hits', 'prefix_miss_private',
                           'prefix_miss_routine', 'prefix_retained_bytes_min',
                           'rewrite_analysis_builds', 'inline_observation_callers',
                           'inline_observation_queries', 'inline_observation_points'}
        bitmap = re.search(r'global_MACHINE_bitmap = ACTIONC_ORIGIN \+ \$([\dA-F]+)', listing)
        margin = 0x9800 - (origin + int(bitmap[1], 16) + 128)
        assert margin >= 0
        body = listing.split('===== PROC MACHINE.PublishSlot ')[1].split('; ===== END PROC')[0]
        assert all(op in body for op in ('LDX #$00', 'INX', 'CPX #$08'))
        assert stats['core_loop_registers_early'] == 10
        assert stats.get('core_callee_scope_fallbacks', 0) == 0
    else:
        assert not changes
    keys = ('materializations', 'inline_trials', 'inline_early_declines', 'emission_invocations',
            'inner_emission_probes', 'loop_layout_trials', 'core_entry_placement',
            'core_callee_scope_fallbacks', 'core_loop_registers_early', 'rewrite_analysis_builds',
            'prefix_executions', 'prefix_hits', 'prefix_miss_private', 'inline_observation_callers',
            'inline_observation_queries', 'inline_observation_points')
    return dict(case=case, goal=goal, build=build, sha256=digest, xex=len(data),
                loaded_last=f'${last:04X}', font_margin=margin,
                **{k: stats.get(k, 0) for k in keys})


def timings(work, out, products):
    rounds = records(work / 'timing-O2.jsonl') + records(work / 'timing-other.jsonl')
    repeats = [r for f in sorted(work.glob('repeat-*.jsonl')) for r in records(f)]
    expected = {(case, goal, build) for case, goal in pairs(rounds) for build in 'CA'}
    assert {(r['case'], r['goal'], r['build']) for r in repeats} == expected
    summary = []
    for product in products:
        key = {k: product[k] for k in ('case','goal','build')}
        for batch, rows in [('main',rounds),('repeat',repeats)]:
            selected = [r for r in rows if all(r[k] == v for k,v in key.items())]
            if batch == 'repeat' and not selected:
                continue
            assert [r['round'] for r in selected] == [0,1,2,3]
            assert all(r['sha256'] == product['sha256'] for r in selected)
            times = [r['wall_s'] for r in selected[1:]]
            lines = selected[0]['lines']
            summary.append(dict(**key,batch=batch,lines=lines,min_s=round(min(times),3),
                                median_s=round(median(times),3),max_s=round(max(times),3),
                                lines_per_s=round(lines/median(times),1)))
    write(out / 'timings.csv', summary)
    write(out / 'rounds.csv', [dict(batch=batch, **{k:v for k,v in r.items() if k != 'sha256'})
          for batch, rows in [('main',rounds),('repeat',repeats)] for r in rows])


if __name__ == '__main__':
    assert __debug__
    work, out = map(Path, sys.argv[1:3])
    out.mkdir(exist_ok=True)
    assert inputs(work) == read(work/'inputs.csv') == read(HERE.parent/'6502-bounded-selection/inputs.csv')
    controls = [r for r in read(HERE.parent/'6502-loop-registers/images.csv') if r['build']=='B']
    assert len(controls)==12
    decisions(work,out)
    products = [image(work, c, z) for c in controls for z in 'ABC']
    write(out/'images.csv', products)
    if '--images-only' not in sys.argv:
        timings(work, out, products)
