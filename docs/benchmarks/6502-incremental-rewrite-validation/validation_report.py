"""Reconcile logical validation order, applications, retained evidence and output."""
from collections import Counter
from itertools import combinations
from pathlib import Path
import sys

from measure_validation import HERE, MODES, jobs, matrix, read, save
from callee_report import history, match, vm, check_claim
from compare import events, manifest, summarize
from publish import batches, image
from report import rows


def reconcile(records, ordered, work):
    probes = Counter(r['probe'] for r in records)
    hits = probes['Hit']
    fresh = work.get('late_cleanup_preservation_replays', 0)
    if (ordered != [r['family'] for r in records]
            or len(records) != fresh + hits
            or len(records) != work.get('rewrite_validation_checks', 0)
            or hits != work.get('rewrite_validation_hits', 0)
            or fresh != work.get('rewrite_validation_fresh', 0)):
        raise ValueError('validation counts or history diverged')
    if any(r['probe'] == 'Hit' and (not r['valid'] or r['family'] not in
                                     ('PointerBytePlusOne', 'RegisterCopies'))
           for r in records):
        raise ValueError('bad hit')
    return hits


def inspect(root, label, case, goal, original):
    out = root / label / goal / case
    summary = summarize(out)
    policy = {'S': 'Strict', 'E': 'Estimated'}[label[0]]
    if manifest(out)['selection_policy'] != policy:
        raise ValueError(f'wrong policy for {label}')
    digest, visits, stages, outcomes = history(out)
    status = vm(out, case)
    fails = label[0] == 'S' and case == 'robot-standalone' and goal in ('O2', 'O3')
    if status[0] != ('fail' if fails else 'pass'):
        raise ValueError(f'unexpected VM status at {out}')
    work = summary['work']
    check_claim(work, read(out / 'ledger.json'), visits)
    if work.get('sizing_walks') or any(v for k, v in work.items() if k.endswith('_fallbacks')):
        raise ValueError(f'unexpected sizing or fallback at {out}')
    ordered, records = [], []
    for event, _ in events(out):
        if event['kind'] == 'preservation-family':
            ordered.append(event['data']['family'])
        elif event['kind'] == 'rewrite-validation':
            records.append(event['data'])
    old = label[1:] == 'Base'
    hits = 0 if old else reconcile(records, ordered, work)
    verdicts = [(r['history'], r['position'], r['family'], r['edit'], r['valid']) for r in records]
    if original is not None:
        before, first_digest, reference, checks = original
        match(summary, before)
        if digest != first_digest or status != reference or (not old and verdicts != checks):
            raise ValueError(f'different selection history, proof results or VM results at {out}')
        for k in ('procedure_tail_replays', 'procedure_binding_replays', 'regional_relinks',
                  'regional_rejections', 'procedure_planned_routines', 'budget_admissions'):
            if before['work'].get(k, 0) != work.get(k, 0):
                raise ValueError(f'changed {k} at {out}')
    site = [r['work'] for r in stages if r['file'].endswith('/pointer_byte_plus_one.rs')
            and r['phase'] == 'other' and r['path'] == 'request']
    counts = dict(checks=len(ordered), hits=hits,
                  fresh=work.get('late_cleanup_preservation_replays', 0),
                  pointer_builds=sum(item['builds'] for item in site),
                  pointer_visits=sum(item['visits'] for item in site),
                  register_hits=sum(r['family'] == 'RegisterCopies' and r['probe'] == 'Hit'
                                    for r in records),
                  copies=work.get('rewrite_validation_copies', ''),
                  peak_snapshots=work.get('rewrite_validation_peak_snapshots', ''),
                  rejected=outcomes['declined'], invalidated=outcomes['invalidated'])
    counts.update((k, work.get(k, 0)) for k in (
        'callee_analysis_visits', 'procedure_tail_replays', 'procedure_binding_replays',
        'regional_relinks', 'materializations', 'plan_form_passes', 'plan_layout_solves',
        'byte_encodings', 'sizing_walks', 'selection_fallbacks'))
    results = dict(**image(out, case), history_sha256=digest, listing_sha256=matrix.digest(out / 'listing'))
    return (summary, digest, status, verdicts), counts, results, records


def audit(root, full):
    builds, samples, checks, work, probes = [], [], [], [], []
    previous = HERE.parent / '6502-incremental-callee-analysis'
    images = {(r['build'][0], r['case'], r['goal']): r
              for r in rows(previous / 'qualification.csv') if r['build'][1:] == 'Delta'}
    for p in 'SE':
        for mode in ('Base', *MODES):
            label = p + mode
            folder = root / label
            source = read(folder / 'source.json')
            for name, digest in source['hashes'].items():
                if matrix.digest(folder / name) != digest:
                    raise ValueError(f'changed {label} {name}')
            if (folder / 'changes.patch').stat().st_size:
                raise ValueError(f'uncommitted sources in {label}')
            builds.append(dict(build=label, revision=source['revision'], host=source['host'],
                               mode=MODES.get(mode, 'pre-change'), **source['hashes'],
                               inputs_sha256=matrix.digest(root / 'inputs.csv')))
            probe = list(rows(folder / 'probe.csv'))
            if sorted((r['build'], r['case'], r['goal']) for r in probe) != sorted(
                    (label, c, g) for c, g, _ in jobs(root)):
                raise ValueError(f'missing allocation probe for {label}')
            probes.extend(probe)
        for case, goal, args in jobs(root, full):
            reference = None
            modes = ['Fresh', 'Both']
            if goal == 'O2' and case != 'robot-standalone':
                modes += ['Base', 'Pointer', 'Shared', 'Exact', 'Reads']
            for mode in modes:
                label = p + mode
                info = dict(build=label, case=case, goal=goal)
                current, counts, result, detail = inspect(root, label, case, goal, reference)
                if reference is None:
                    old = images[p, case, goal]
                    old['history_sha256'] = old['procedure_sha256']
                    if any(str(value) != old[key] for key, value in result.items()):
                        raise ValueError(f'changed output against previous release at {label} {case} {goal}')
                    reference = current
                    if current[0]['inputs'] != dict(args=args, inputs=matrix.digest(root / 'inputs.csv')):
                        raise ValueError('stale input')
                work.append(dict(**info, **counts))
                checks.append(dict(**info, **result))
                samples.extend(dict(**info, **r) for r in detail)
                print(label, case, goal, counts['checks'], counts['hits'], flush=True)
    for name, table in [('builds', builds), ('work', work), ('checks', samples),
                        ('qualification', checks), ('allocations', probes)]:
        save(HERE / (name + '.csv'), table)


def timings(root, full):
    times, samples = [], []
    for p in 'SE':
        labels = [p + m for m in ['Base', *MODES]]
        for pair in combinations(labels, 2):
            key = '-'.join(pair)
            data = list(rows(root / (key + '.controls.csv')))
            matrix_pair = full and pair == (p + 'Fresh', p + 'Both')
            if matrix_pair:
                data.extend(rows(root / (key + '.matrix.csv')))
            selected = list(jobs(root, matrix_pair))
            if {(r['case'], r['goal']) for r in data} != {(c, g) for c, g, _ in selected}:
                raise ValueError(f'wrong timing cases for {pair}')
            for case, goal, _ in selected:
                group = [r for r in data if (r['case'], r['goal']) == (case, goal)]
                a, b = batches(group, pair)
                times.append(dict(pair=key, case=case, goal=goal, left_s=a['median_s'],
                                  right_s=b['median_s'], samples=a['samples'],
                                  change_pct=round(100 * (b['median_s'] / a['median_s'] - 1), 2),
                                  left_rss_kib=a['rss_kib'], right_rss_kib=b['rss_kib']))
                samples.extend(dict(pair=key, **r) for r in group)
    save(HERE / 'samples.csv', samples)
    save(HERE / 'times.csv', times)


if __name__ == '__main__':
    source = Path(sys.argv[1])
    {'audit': audit, 'timings': timings}[sys.argv[2]](source, '--full' in sys.argv)
