"""Verify final listings and join standalone inline evidence to the selected images."""
from hashlib import sha256
import json
from pathlib import Path
import re
from statistics import median
import struct
import sys

from py65.devices.mpu6502 import MPU

from collect import read, write

CALLERS = {30: 'TryClimb', 34: 'Jump', 37: 'Walk'}
WORK = ('materializations', 'emission_invocations', 'inner_emission_probes',
        'inline_trials', 'inline_early_declines', 'inline_candidate_materializations',
        'inline_layout_trials', 'inline_paired_states', 'inline_graph_edges', 'core_entry_placement',
        'core_callee_scope_fallbacks', 'core_loop_registers_early', 'rewrite_analysis_builds',
        'prefix_requests', 'prefix_hits', 'prefix_executions')


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def check_listing(text, data):
    """Reconstruct the payload and RUNAD vector from an LF or CRLF listing."""
    listing = text.replace('\r\n', '\n')
    assert '; Runtime: standalone\n' in listing
    origin, last = struct.unpack_from('<HH', data, 2)
    assert f'ACTIONC_ORIGIN = ${origin:04X}\n' in listing
    label = re.search(r'DTA A\((proc_\w+)\)', listing)[1] + ':'
    pc = origin
    run = None
    code = bytearray()
    for line in listing.splitlines():
        if line == label:
            run = pc
        match = re.search(r'; \$([0-9A-F]{4}): ((?:[0-9A-F]{2} ?)+)', line)
        if match:
            assert pc == int(match[1], 16)
            chunk = bytes.fromhex(match[2])
            code.extend(chunk)
            pc += len(chunk)
    assert run is not None and pc == last+1
    assert data == struct.pack('<HHH', 0xffff, origin, last) + code + struct.pack('<HHH', 0x2e2, 0x2e3, run)
    return listing, origin, last


def procedure(listing, name):
    head = f'; ===== PROC {name} '
    assert listing.count(head) == 1
    body = listing.split(head)[1].split('; ===== END PROC')[0]
    start, end = re.match(r'\$([0-9A-F]+)\.\.\$([0-9A-F]+)', body).groups()
    return body, int(end, 16)-int(start, 16)


def image(work, row):
    build, case, goal = row['build'], row['case'], row['goal']
    stem = work / build / goal / case
    data = stem.with_suffix('.xex').read_bytes()
    text = stem.with_suffix('.asm').read_text()
    listing, origin, last = check_listing(text, data)
    assert check_listing(text.replace('\n', '\r\n'), data)[0] == listing
    assert sha256(data).hexdigest() == row['sha256']
    stats = json.loads(stem.with_suffix('.json').read_text())
    assert stats.get('core_callee_scope_fallbacks', 0) == 0
    assert stats.get('inline_layout_trials', 0) == 0
    game, margin, calls = case.startswith('robot'), None, None
    if game:
        bitmap = re.search(r'global_MACHINE_bitmap = ACTIONC_ORIGIN \+ \$([\dA-F]+)', listing)
        margin = 0x9800 - (origin + int(bitmap[1], 16) + 128)
        assert margin >= 0
        body, _ = procedure(listing, 'MACHINE.PublishSlot')
        assert all(op in body for op in ('LDX #$00', 'INX', 'CPX #$08'))
        assert stats['core_loop_registers_early'] == 10
        assert stats['inline_trials'] == stats['inline_candidate_materializations'] == 3
        assert not stats.get('inline_early_declines', 0)
        # Size builds can share the return sequences with another routine.
        # Execute both destinations and check the public result and stack.
        ladder, _ = procedure(listing, 'PLAY.Ladder')
        entry = int(ladder[1:5], 16)
        ram = bytearray(65536)
        ram[origin:last+1] = data[6:6+last-origin+1]
        for tile in range(256):
            cpu = MPU(memory=ram, pc=entry)
            cpu.a, ram[0xa0] = tile, 0xff
            cpu.stPushWord(0x1fff)
            for _ in range(16):
                cpu.step()
                if cpu.pc == 0x2000:
                    break
            assert cpu.pc == 0x2000 and cpu.sp == 255 and ram[0xa0] == int(tile in (22, 23))
        calls = listing.count('JSR.A proc_PLAY_Ladder')
        climb, _ = procedure(listing, 'PLAY.TryClimb')
        loads = re.findall(r'LDA.A global_PLAY_(floor|above|below)\b', climb)
        assert loads[:4] == ['floor', 'above', 'floor', 'below']
    else:
        assert not stats.get('inline_trials', 0)
        assert data == (work / 'A' / goal / (case+'.xex')).read_bytes()
        assert listing == (work / 'A' / goal / (case+'.asm')).read_text()
    base = json.loads((work / 'A' / goal / (case+'.json')).read_text())
    for key in WORK[:6]:
        assert base.get(key, 0) == stats.get(key, 0)
    return listing, dict(build=build, case=case, goal=goal, sha256=row['sha256'],
                         xex=len(data), delta=row['delta'], loaded_last=f'${last:04X}',
                         font_margin=margin, ladder_calls=calls, **{k: stats.get(k, 0) for k in WORK})


def evidence(trace, listing, groups, paths, balances):
    key = {k: trace[k] for k in ('build', 'case', 'goal')}
    group = None
    callers = set()
    for event in trace['events']:
        d, kind = event['data'], event['kind']
        if kind == 'inline-byte-product-site':
            continue
        if kind == 'inline-growth-estimate':
            assert group is None and d['caller'] not in callers
            callers.add(d['caller'])
            caller = CALLERS[d['caller']]
            ids = dict(**key, caller=caller, callee=d['callee'])
            group = dict(**ids, sites=d['sites'], estimate=d['estimated_growth_bytes'])
            attempt = event['attempt']
            continue
        assert group and event['attempt'] == attempt
        if kind != 'goal-comparison':
            assert (CALLERS[d['caller']], d['callee']) == (caller, ids['callee'])
        if kind == 'inline-expansion':
            group['form'] = d['form']
        elif kind == 'inline-layout':
            assert 'caller_before' not in group
            group.update(caller_before=d['caller_before'], caller_trial=d['caller_after'],
                         proposed_caller=d['caller_after']-d['caller_before'],
                         proposed_image=d['image_delta'], before_end=d['before_end'], trial_end=d['after_end'])
        elif kind == 'inline-path-cost':
            independent = d['old_min']-d['new_max']
            assert independent == d.get('independent', independent) and d['penalty'] == 0
            paths.append(dict(**ids, block=d['block'], exit=d['exit'], sites=d['sites'],
                              calls=' '.join(map(str, d.get('calls', []))), old_min=d['old_min'],
                              old_max=d.get('old_max'), new_min=d.get('new_min'), new_max=d['new_max'],
                              independent=independent, proof=d.get('proof', 'legacy'),
                              saved=d['saved'], required=d['required']))
        elif kind == 'inline-path-balance':
            balances.append({**ids, 'class': d['class'], 'minimum_saved': d['minimum_saved'],
                             'balance': d['balance'], 'path': ' '.join(map(str, d['path']))})
        elif kind == 'goal-comparison':
            assert group['proposed_image'] == d['image_delta']
            assert d['proposed_charge'] == max(0, d['image_delta'], group['proposed_caller'])
            group.update(timing=d['timing'], charge=d['proposed_charge'], committed_charge=d['committed_charge'])
        elif kind == 'inline-selection':
            win = d['outcome'] == 'applied'
            body, size = procedure(listing, 'PLAY.' + caller)
            calls = body.count('JSR.A proc_PLAY_Ladder')
            assert calls == (0 if win else group['sites'])
            if win:
                assert 'STA.Z $A0' in body
            group.update(outcome=d['outcome'], committed_caller=group['proposed_caller'] if win else 0,
                         committed_image=group['proposed_image'] if win else 0,
                         committed_end=group['trial_end'] if win else group['before_end'],
                         final_caller=size, final_calls=calls)
            groups.append(group)
            group = None
        else:
            raise ValueError(event)
    assert group is None and callers == CALLERS.keys()


def report(work, out):
    groups, paths, balances, images = [], [], [], []
    for build in 'ABC':
        traces = {(t['case'], t['goal']): t for t in records(work / (build+'-decisions.jsonl'))}
        for row in read(work / build / 'images.csv'):
            listing, product = image(work, row)
            images.append(product)
            if row['case'].startswith('robot'):
                evidence(traces[row['case'], row['goal']], listing, groups, paths, balances)
    assert len(images) == 27 and len(groups) == 54
    write(out / 'images.csv', images)
    write(out / 'decisions.csv', groups)
    write(out / 'costs.csv', paths)
    write(out / 'balances.csv', balances)
    timings(work, out, images)


def timings(work, out, images):
    if not (work / 'timing.jsonl').exists():
        return
    rows = records(work / 'timing.jsonl')
    if len(rows) < 108:
        return
    assert len(rows) == 108
    summary = []
    for image_row in images:
        build, case, goal = (image_row[k] for k in ('build', 'case', 'goal'))
        repeat = work / f'repeat-{case}-{goal}.jsonl'
        batches = [('initial', rows)]
        if repeat.exists() and build != 'B':
            batches.append(('repeat', records(repeat)))
        for batch, samples in batches:
            selected = [r for r in samples if (r['case'], r['goal'], r['build']) == (case, goal, build)]
            assert [r['round'] for r in selected] == [0, 1, 2, 3]
            assert all(r['sha256'] == image_row['sha256'] for r in selected)
            times = [r['wall_s'] for r in selected[1:]]
            lines = selected[0]['lines']
            summary.append(dict(case=case, goal=goal, batch=batch, build=build, lines=lines,
                                min_s=round(min(times), 3), median_s=round(median(times), 3),
                                max_s=round(max(times), 3), lines_s=round(lines/median(times), 1)))
    write(out / 'timing.csv', summary)


if __name__ == '__main__':
    assert __debug__
    report(*map(Path, sys.argv[1:]))
