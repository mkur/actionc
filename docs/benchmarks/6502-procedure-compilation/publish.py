"""Produce the standalone result tables from immutable captures and paired runs."""

import sys
from collections import Counter, defaultdict
from itertools import combinations
from pathlib import Path
from statistics import median

from audit import LABELS, ORACLES, check_claim, vm

# isort: split
from compare import decisions, events, jobs, manifest, matrix, read
from evidence import save
from report import rows

NAME = {key: ('B' if value == 'Established' else value) for key, value in LABELS.items()}
WORK = (
    'materializations',
    'form_selection_passes',
    'plan_form_passes',
    'plan_layout_solves',
    'plan_layout_iterations',
    'plan_relaxation_iterations',
    'plan_reselected_blocks',
    'sizing_walks',
    'byte_encodings',
    'routines_lowered',
    'regional_expansions',
    'regional_blocks',
    'regional_ops',
    'regional_relinks',
    'procedure_unique_expansions',
    'procedure_repeat_expansions',
    'procedure_unique_blocks',
    'procedure_repeat_blocks',
    'procedure_shared_blocks',
    'procedure_lowering_hits',
    'procedure_binding_invalidations',
    'procedure_binding_replays',
    'procedure_tail_replays',
    'procedure_moved_frames',
    'procedure_invalidated_users',
    'procedure_estimated_orders',
    'procedure_estimated_changes',
    'procedure_call_predictions_declined',
    'procedure_contract_changes',
    'regional_program_bytes_min',
    'procedure_retained_blocks',
    'procedure_superseded_blocks',
)


def batches(items, pair):
    keys = [(r['build'], r['reverse'], r['round']) for r in items]
    passes = {int(r['reverse']) for r in items}
    if passes not in ({0}, {0, 1}) or sorted(keys) != sorted(
        (k, str(i), str(n)) for i in passes for k in pair for n in range(1, 4)
    ):
        raise ValueError(f'incomplete paired timing for {pair}')
    return [
        {
            'samples': len(values),
            'median_s': round(median(float(r['wall_s']) for r in values), 6),
            'rss_kib': median(int(r['rss_kib']) for r in values),
        }
        for k in pair
        for values in [[r for r in items if r['build'] == k]]
    ]


def productivity(out, info):
    passes = defaultdict(Counter)
    visits = []
    for event, _ in events(out):
        d = event['data']
        if event['kind'] == 'procedure-expand':
            visits.append(d['routine'])
        if event['kind'] == 'procedure-late':
            bucket = passes['Late(' + d['family'] + ')']
            bucket['visits'] += 1
            bucket[d['outcome']] += 1
            bucket[d['outcome'] + '_us'] += d['micros']
        if event['kind'] == 'procedure-outcome':
            passes[d['family']]['retained' if d['retained'] else 'superseded'] += 1
    counts = manifest(out)['work']
    check_claim(counts, read(out / 'ledger.json'), visits)
    for k in ('retained', 'superseded'):
        if sum(c[k] for c in passes.values()) != counts.get('procedure_' + k + '_blocks', 0):
            raise ValueError(f'wrong final count for {k}')
    for family, counts in sorted(passes.items()):
        yield dict(
            **info,
            family=family,
            **{
                k: counts[k]
                for k in (
                    'visits',
                    'unchanged',
                    'accepted',
                    'invalidated',
                    'unchanged_us',
                    'accepted_us',
                    'invalidated_us',
                    'retained',
                    'superseded',
                )
            },
        )


def image(out, case, study=False):
    end = decisions(out)[-1]
    files = ['xex', 'diagnostics'] if study else ['xex', 'output', 'diagnostics']
    status, cycles, obs, abi = vm(out, case)
    return dict(
        xex=(out / 'xex').stat().st_size,
        end=hex(end),
        vm=status,
        observations=obs,
        abi=abi,
        cycles=' '.join(f'{k}={v}' for k, v in cycles.items()),
        **{k + '_sha256': matrix.digest(out / k) for k in files},
    )


def validate(folder, args, work):
    if read(folder / 'input.json') != {
        'args': args,
        'inputs': matrix.digest(work / 'inputs.csv'),
    }:
        raise ValueError(f'wrong input for {folder}')


def item(path, case, goal):
    [found] = [r for r in rows(path) if (r['case'], r['goal']) == (case, goal)]
    return found


def publish(work, dest, timed=True):
    builds = []
    for label in [*NAME, *ORACLES.values(), 'Study']:
        folder = work / label
        source = read(folder / 'source.json')
        for file, digest in source['hashes'].items():
            if matrix.digest(folder / file) != digest:
                raise ValueError('stale compiler or patch')
        if (folder / 'changes.patch').stat().st_size:
            raise ValueError('uncommitted sources')
        builds.append(
            dict(
                label=label,
                revision=source['revision'],
                host=source['host'],
                selection_policy=manifest(folder / 'O2/tn-standalone')['selection_policy'],
                inputs_sha256=matrix.digest(work / 'inputs.csv'),
                **source['hashes'],
            )
        )
    tables, visits, workload, pairs, samples, study = [], [], [], [], [], []
    for case, goal, args in jobs(work, True):
        for label, display in NAME.items():
            root = work / label
            out = root / goal / case
            validate(out, args, work)
            actual = manifest(out)
            if actual['selection_policy'] != LABELS[label]:
                raise ValueError(f'incorrect selection policy in {out}')
            info = {'case': case, 'goal': goal, 'build': display}

            allocations = item(root / 'allocations.csv', case, goal)
            metrics = item(root / 'work.csv', case, goal)
            if int(metrics['fallbacks']):
                raise ValueError('unexpected fallback')
            tables.append(
                dict(
                    **info,
                    **image(out, case),
                    **{k: allocations[k] for k in ('requests', 'bytes', 'peak')},
                )
            )
            workload.append(
                dict(
                    **info,
                    **{k: actual['work'].get(k, 0) for k in WORK},
                    proof_replays=metrics['proof_replays'],
                    fallbacks=metrics['fallbacks'],
                )
            )
            if label != 'Control':
                visits.extend(productivity(out, info))
        if goal == 'O2' and case != 'robot-standalone':
            for label in ['Neither', 'Source', 'Homes', 'Both']:
                out = work / label / goal / case
                validate(out, args, work)
                disabled = (out / 'disabled').read_text()
                axes = [
                    e['data']['disabled'] for e, _ in events(out) if e['kind'] == 'procedure-study'
                ]
                if axes != [disabled]:
                    raise ValueError('wrong study switches')
                study.append(
                    dict(case=case, axes=label, disabled=disabled, **image(out, case, True))
                )
        if timed:
            for pair in combinations(NAME, 2):
                path = work / ('-'.join(pair) + '.csv')
                data = [r for r in rows(path) if (r['case'], r['goal']) == (case, goal)]
                title = '-'.join(NAME[k] for k in pair)
                for k, stats in zip(pair, batches(data, pair), strict=True):
                    pairs.append(dict(pair=title, case=case, goal=goal, build=NAME[k], **stats))
                samples.extend(dict(pair=title, **dict(r, build=NAME[r['build']])) for r in data)
    for name, data in [
        ('builds', builds),
        ('qualification', tables),
        ('work', workload),
        ('productivity', visits),
        ('composition', study),
        ('times', pairs),
        ('samples', samples),
    ]:
        if data:
            save(dest / (name + '.csv'), data)
    save(
        dest / 'candidate-profile.csv',
        [r for l in ['Strict', 'Forecast'] for r in rows(work / l / 'profile.csv')],
    )


if __name__ == '__main__':
    publish(Path(sys.argv[1]), Path(sys.argv[2]))
