"""Validate the paired study, keep raw observations and compute the gate."""
from collections import Counter
import csv
from hashlib import sha256
import json
from pathlib import Path
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
CASES = ('tn-standalone', 'robot-full')
ARMS = ('estimated', 'late', 'early')
ONE = ('materializations', 'form_selection_passes', 'plan_form_passes',
       'plan_layout_solves', 'byte_encodings', 'procedure_binding_trials')
ZERO = ('sizing_walks', 'core_callee_scope_fallbacks', 'budget_admissions',
        'procedure_full_selection_denied', 'procedure_full_expansion_denied')
DETAIL = ('procedure_tail_replays', 'procedure_binding_replays',
          'regional_acceptances', 'regional_rejections', 'regional_core_deferrals',
          'procedure_call_predictions_declined', 'regional_expansions', 'regional_relinks', 'regional_blocks',
          'binding_block_selections', 'procedure_unique_expansions',
          'procedure_repeat_expansions', 'procedure_unique_blocks',
          'procedure_repeat_blocks', 'procedure_selected_ops',
          'procedure_block_revisions', 'procedure_retained_blocks',
          'procedure_superseded_blocks', 'callee_analysis_visits',
          'rewrite_validation_checks', 'late_cleanup_preservation_replays',
          'procedure_inline_replays', 'placement_relocation_replays')


def save(path, rows):
    with path.open('w', newline='') as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator='\n')
        writer.writeheader()
        writer.writerows(rows)


def controls(path):
    with (HERE.parent / '6502-standalone-cost/work.csv').open(newline='') as f:
        baseline = {r['case']: r for r in csv.DictReader(f) if r['stage'] == 'estimated'}
    result = {}
    for case in CASES:
        image = (path / 'Forecast/O2' / case / 'xex').read_bytes()
        if sha256(image).hexdigest() != baseline[case]['xex_sha256']:
            raise ValueError(f'changed control {case}')
        h = 0xcbf29ce484222325
        for b in image:
            h = ((h ^ b) * 0x100000001b3) % 2**64
        result[case] = f'{h:016x}'
    return result


def parse(text, mode, hashes):
    records = [json.loads(line.partition('PLACEMENT ')[2])
               for line in text.splitlines() if 'PLACEMENT ' in line]
    if 'test result: ok. 1 passed' not in text:
        raise ValueError(f'incomplete run {mode}')
    timed = mode == 'time'
    expected = []
    for case in CASES:
        for batch in range(2 if timed else 1):
            for i in range(1, 4 if timed else 2):
                order = ARMS + (('repeat',) if timed else ())
                for arm in (reversed(order) if (batch+i) % 2 else order):
                    expected.append((case, batch, i, arm))
    if [(r['name'], r['batch'], r['round'], r['arm']) for r in records] != expected:
        raise ValueError(f'wrong order or sample count for {mode}')
    for r in records:
        if hashes[r['name']] != r['hash'] or r['entries'] != [[int(r['arm'] != 'early')]*3, [1]*3]:
            raise ValueError('wrong image or path')
        if timed and (any(r['alloc']) or r['work'] or not all(r['whole'] + r['interval'])):
            raise ValueError('invalid timing')
    return records


def timings(rows):
    raw, pairs, summary = [], [], []
    for r in rows:
        item = {key: r[key] for key in ('name', 'batch', 'round', 'arm', 'hash')}
        for field in ('whole', 'interval', 'check', 'capture'):
            for clock, value in zip(('wall', 'cpu'), r[field], strict=True):
                item[f'{field}_{clock}_us'] = value
        raw.append(item)
    for case in CASES:
        for batch in range(2):
            subset = [r for r in raw if r['name'] == case and r['batch'] == batch]
            samples = []
            for i in range(1, 4):
                arms = {r['arm']: r for r in subset if r['round'] == i}
                row = dict(name=case, batch=batch, round=i)
                for key in ('whole_wall_us', 'whole_cpu_us', 'interval_wall_us', 'interval_cpu_us'):
                    a, b, c, d = (arms[k][key] for k in (*ARMS, 'repeat'))
                    row.update({f'saved_{key}': b-c, f'noise_{key}': abs(b-d),
                                f'optimistic_{key}': a-c})
                samples.append(row)
            pairs.extend(samples)
            result = dict(name=case, batch=batch)
            for k in list(row)[3:]:
                result[k] = median(r[k] for r in samples)
            for arm in (*ARMS, 'repeat'):
                for k in ('whole_wall_us', 'whole_cpu_us', 'interval_wall_us', 'interval_cpu_us'):
                    result[f'{arm}_{k}'] = median(r[k] for r in subset if r['arm'] == arm)
            result['passes'] = result['saved_whole_wall_us'] > result['noise_whole_wall_us']
            summary.append(result)
    return raw, pairs, summary


def ledger(work, allocation):
    result = []
    for r, alloc in zip(work, allocation, strict=True):
        counts = Counter(r['work'])
        if any(counts[k] != 1 for k in ONE) or any(counts[k] for k in ZERO):
            raise ValueError(f'work limits {counts}')
        if counts['procedure_block_revisions'] != counts['procedure_retained_blocks'] + counts['procedure_superseded_blocks']:
            raise ValueError('unaccounted revisions')
        for unit in ('blocks', 'expansions'):
            if counts['regional_'+unit] != (counts['procedure_unique_'+unit] +
                                            counts['procedure_repeat_'+unit]):
                raise ValueError(f'unaccounted regional {unit}')
        if counts['regional_relinks'] != counts['regional_acceptances'] + counts['regional_rejections'] + 1:
            raise ValueError('unaccounted relink or extra placement')
        if not all(alloc['alloc']) or alloc['work']:
            raise ValueError('missing or traced allocation counts')
        item = dict(name=r['name'], arm=r['arm'], requests=alloc['alloc'][0],
                    peak_bytes=alloc['alloc'][1])
        item.update({k: counts[k] for k in (*ONE, *ZERO, *DETAIL)})
        result.append(item)
    return result


def report(inputs, captures, dest):
    hashes = controls(captures)
    def load(mode):
        data = (inputs / (mode+'.log')).read_bytes().decode()
        rows = parse(data, mode, hashes)
        if rows != parse(data.replace('\r\n', '\n').replace('\n', '\r\n'), mode, hashes):
            raise ValueError('line endings changed rows')
        return rows
    raw, pairs, summary = timings(load('time'))
    work = ledger(load('work'), load('alloc'))
    dest.mkdir(exist_ok=True, parents=True)
    for name, rows in zip(('raw', 'paired', 'medians', 'work'), (raw, pairs, summary, work)):
        save(dest / (name+'.csv'), rows)
    print('continue' if all(r['passes'] for r in summary) else 'stop')


if __name__ == '__main__':
    report(*map(Path, sys.argv[1:]))
