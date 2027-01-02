"""Audit typed standalone controls, selection history and actual solver work."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys

from pairs import HERE, MODES, POLICIES, jobs
from audit import check_claim, match, vm
from compare import events, manifest, matrix, read, summarize
from evidence import save
from publish import image, item
from report import rows

REPLAY = ('procedure_tail_replays', 'procedure_binding_replays', 'regional_relinks')
WORK = ('requests', 'builds', 'updates', 'hits', 'rounds', 'visits', 'body',
        'dependency', 'equal', 'retained', 'rebuilds')
CAUSES = ('coverage', 'shared-inputs', 'recursive', 'publication')


def reconcile(data):
    counts = Counter({k: data.get(k, 0) for k in WORK if k != 'rebuilds'})
    counts['hits'] = counts['requests'] - counts['updates'] - counts['builds']
    causes = data.get('rebuilds', {})
    counts['rebuilds'] = sum(causes.values())
    if (set(causes) - set(CAUSES) or counts['hits'] < 0
            or counts['builds'] < counts['rebuilds']
            or counts['visits'] < counts['body'] + counts['dependency']
            or counts['equal'] > counts['body'] + counts['dependency']):
        raise ValueError(f'inconsistent solve counts {data}')
    counts.update(causes)
    return counts


def history(folder, historic_strict=False):
    digest = hashlib.sha256()
    stages, visits, outcomes = [], [], Counter()
    for event, _ in events(folder):
        kind, data = event['kind'], event['data']
        if kind == 'callee-analysis':
            stages.append(data)
        if kind == 'procedure-expand':
            visits.append(data['routine'])
        if kind == 'procedure-late':
            data.pop('micros')
            outcomes[data['outcome']] += 1
        if historic_strict and kind == 'procedure-call-prediction':
            # 9fcd0ad9 changed Estimated's limit. Strict logs the limit
            # but cannot skip a call on this evidence. Retain the decision.
            if data['skipped']:
                raise ValueError('Strict skipped a predicted call')
            data.pop('limit')
        if kind == 'procedure-capture' and not data['accepted']:
            outcomes['declined'] += 1
        if kind.startswith(('procedure-', 'preservation-', 'regional-', 'plan-')):
            digest.update(json.dumps([kind, data], sort_keys=True).encode())
    return digest.hexdigest(), visits, stages, outcomes


def work_rows(info, stages, totals, baseline):
    activity = Counter()
    for stage in stages:
        counts = reconcile(stage['work'])
        if stage['phase'] != 'diagnostic':
            activity.update(counts)
        site = stage['file'].partition('mir6502/')[-1] + '#' + str(stage['line'])
        yield dict(**info, path=stage['path'], phase=stage['phase'],
                   policy=stage['policy'], site=site,
                   **{k: counts[k] for k in (*WORK, *CAUSES)})
    if not baseline:
        for key in ('requests', 'builds', 'updates', 'visits', 'rounds'):
            if activity[key] != totals.get('callee_analysis_' + key, 0):
                raise ValueError(f'{key} tracking mismatch in {info}')
        if not activity['requests']:
            raise ValueError('missing analysis charges')


def identity(work, label, mode):
    folder = work / label
    source = read(folder / 'source.json')
    for file, digest in source['hashes'].items():
        if matrix.digest(folder / file) != digest:
            raise ValueError(f'stale {label} {file}')
    if (folder / 'changes.patch').stat().st_size:
        raise ValueError('uncommitted sources')
    return dict(build=label, policy=POLICIES[label[0]], analysis=MODES[mode],
                revision=source['revision'], host=source['host'], platform=source['platform'],
                rust=source['rust'].splitlines()[0], inputs_sha256=matrix.digest(work / 'inputs.csv'),
                **source['hashes'])


def audit(work, previous, dest):
    builds, summary, phases, images = [], [], [], []
    for prefix, policy in POLICIES.items():
        labels = {mode: prefix + mode for mode in MODES}
        builds.extend(identity(work, label, mode) for mode, label in labels.items())
        for case, goal, args in jobs(work, True):
            reference = previous / ('Strict' if prefix == 'S' else 'Forecast') / goal / case
            expected = summarize(reference)
            if expected['inputs'] != {'args': args, 'inputs': matrix.digest(work / 'inputs.csv')}:
                raise ValueError(f'wrong input for {reference}')
            reference_history = history(reference, prefix == 'S')[0]
            current_history = None
            status = vm(reference, case)
            fails = prefix == 'S' and case == 'robot-standalone' and goal in ('O2', 'O3')
            if status[0] != ('fail' if fails else 'pass'):
                raise ValueError(f'unexpected historic VM status at {reference}')
            for mode, label in labels.items():
                if mode in ('Base', 'Local') and (goal != 'O2' or case == 'robot-standalone'):
                    continue
                folder = work / label / goal / case
                info = dict(build=label, case=case, goal=goal)
                actual = summarize(folder)
                match(actual, expected)
                if manifest(folder)['selection_policy'] != policy or vm(folder, case) != status:
                    raise ValueError(f'policy or VM mismatch at {folder}')
                counts = actual['work']
                digest, visits, stages, outcomes = history(folder)
                if current_history is None:
                    current_history = digest
                    comparable = history(folder, True)[0] if prefix == 'S' else digest
                    if comparable != reference_history:
                        raise ValueError(f'historic procedure mismatch at {folder}')
                if digest != current_history or actual['plan'] != expected['plan']:
                    raise ValueError(f'procedure history mismatch at {folder}')
                check_claim(counts, read(folder / 'ledger.json'), visits)
                metrics = item(work / label / 'work.csv', case, goal)
                if int(metrics['fallbacks']) or any(counts.get(k) != expected['work'].get(k) for k in REPLAY):
                    raise ValueError(f'changed pipeline at {folder}')
                phases.extend(work_rows(info, stages, counts, mode == 'Base'))
                total = Counter()
                for stage in stages:
                    if stage['phase'] != 'diagnostic':
                        total.update(reconcile(stage['work']))
                if ((mode in ('Fresh', 'Local') and total['updates'])
                        or (mode == 'Fresh' and total['hits'])
                        or (mode == 'Delta' and not total['updates'])):
                    raise ValueError(f'wrong analysis configuration at {folder}')
                summary.append(dict(**info, **{k: total[k] if stages else '' for k in WORK},
                    winner_hits=counts.get('callee_winner_hits', 0),
                    **{k: counts.get(k, 0) for k in (*REPLAY, 'materializations',
                       'plan_layout_solves', 'plan_form_passes', 'byte_encodings', 'sizing_walks',
                       'regional_rejections', 'procedure_superseded_blocks')},
                    proof_replays=metrics['proof_replays'], fallbacks=metrics['fallbacks'],
                    captured_declines=outcomes['declined'], late_invalidated=outcomes['invalidated'],
                    late_unchanged=outcomes['unchanged']))
                images.append(dict(**info, **image(folder, case),
                    listing_sha256=actual['hashes']['listing'],
                    decisions_sha256=matrix.digest(folder / 'decisions.json'), procedure_sha256=digest))
    if len({r['revision'] for r in builds if r['analysis'] != 'pre-change'}) != 1:
        raise ValueError('final modes must use the same source')
    save(dest / 'inputs.csv', rows(work / 'inputs.csv'))
    for name, table in [('builds', builds), ('phases', phases), ('work', summary),
                        ('qualification', images)]:
        save(dest / (name + '.csv'), table)


if __name__ == '__main__':
    audit(Path(sys.argv[1]), Path(sys.argv[2]), HERE)
