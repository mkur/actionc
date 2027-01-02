"""Check the same decisions and work reservations before counting avoided work."""
from collections import Counter
from pathlib import Path
import sys

from study import HERE, MODES, measure
from callee_report import history, work_rows
from compare import events
from publish import batches
from report import rows
from validation_report import inspect

REFERENCE = HERE.parent / '6502-incremental-rewrite-validation'
QUALIFIED = 'Facts'
WORK = (
    'persistent_rewrite_requests', 'persistent_rewrite_hits', 'persistent_retention_requests',
    'persistent_retention_hits', 'procedure_binding_invalidations', 'binding_same_input',
    'binding_covered', 'binding_identical_lowering', 'regional_expansions',
    'procedure_local_compilations', 'binding_lowering_hits', 'regional_blocks',
    'binding_block_selections', 'binding_shared_blocks', 'binding_patched_blocks',
)


def accounting(mode, work):
    c = Counter(work)
    shadow = mode == 'Shadow'
    shared = c['binding_shared_blocks'] + c['binding_patched_blocks']
    if (c['procedure_local_compilations'] + c['binding_lowering_hits'] != c['regional_expansions']
            or c['binding_block_selections'] + (0 if shadow else shared) != c['regional_blocks']
            or not c['binding_lowering_hits'] <= c['binding_covered'] <= c['binding_same_input']
            <= c['procedure_binding_invalidations']
            or c['persistent_rewrite_hits'] > c['persistent_rewrite_requests']
            or c['persistent_retention_hits'] > c['persistent_retention_requests']):
        raise ValueError(f'work changed in {mode}')
    if shadow and (c['binding_lowering_hits']
                   or c['binding_identical_lowering'] < c['binding_covered']):
        raise ValueError('shadow substituted a retained result')
    return {k: c[k] for k in WORK}


def measure_work(folder, mode, work):
    counts = accounting(mode, work)
    homes = Counter()
    for stage in work_rows({}, history(folder)[2], work, False):
        if stage['phase'] != 'diagnostic' and stage['policy'] == 'source-homes':
            homes.update({k: stage[k] for k in ('builds', 'requests', 'visits')})
    # The original study recorded these durations in the manifest. New
    # captures keep them only in journal events so work stays deterministic.
    durations = Counter({k: work.get('binding_' + k + '_us', 0) for k in ('lowering', 'tail')})
    for event, _ in events(folder):
        if event['kind'] == 'binding-duration':
            data = event['data']
            durations[data['stage']] += data['micros']
    return dict(**counts, home_requests=homes['requests'], home_builds=homes['builds'],
                home_visits=homes['visits'], lowering_us=durations['lowering'], tail_us=durations['tail'])


def audit(root, previous):
    builds, probes, work, checks = [], [], [], []
    known = {(r['build'], r['case'], r['goal']): r for r in rows(REFERENCE / 'qualification.csv')}
    controls = {(c, g) for c, g, _ in measure.jobs(root)}
    digest = measure.matrix.digest(root / 'inputs.csv')
    for policy in 'SE':
        for mode, setting in MODES.items():
            label = policy + mode
            folder = root / label
            source = measure.read(folder / 'source.json')
            for name, value in source['hashes'].items():
                if measure.matrix.digest(folder / name) != value:
                    raise ValueError(f'changed {label} {name}')
            if (folder / 'changes.patch').stat().st_size:
                raise ValueError(f'uncommitted sources in {label}')
            builds.append(dict(build=label, setting=setting, revision=source['revision'],
                               host=source['host'], inputs_sha256=digest, **source['hashes']))
            probe = list(rows(folder / 'probe.csv'))
            if sorted((r['build'], r['case'], r['goal']) for r in probe) != sorted(
                    (label, c, g) for c, g in controls):
                raise ValueError(f'missing allocation probe for {label}')
            probes.extend(probe)
        for case, goal, args in measure.jobs(root, True):
            old = policy + 'Both'
            before, _, image, _ = inspect(previous, old, case, goal, None)
            if (before[0]['inputs'] != dict(args=args, inputs=digest)
                    or any(str(v) != known[old, case, goal][k] for k, v in image.items())):
                raise ValueError(f'stale reference at {old} {case} {goal}')
            modes = MODES if (case, goal) in controls else ('Off', QUALIFIED)
            for mode in modes:
                label = policy + mode
                info = dict(build=label, case=case, goal=goal)
                current, validation, result, records = inspect(root, label, case, goal, before)
                if image != result or current[3] != before[3]:
                    raise ValueError(f'changed result at {info}')
                counts = measure_work(root / label / goal / case, mode, current[0]['work'])
                if mode in ('Facts', 'All', 'Shadow') and case == 'tn-standalone' and goal == 'O2':
                    if (counts['persistent_retention_requests'], counts['persistent_retention_hits']) != (10, 8):
                        raise ValueError(f'missing pointer retention coverage at {info}')
                families = ('PointerRetention', 'PointerPromotion', 'RegisterCopies',
                            'PointerLoadSharing', 'WordLoadSharing')
                physical = [row for row in records if row['family'] in families]
                work.append(dict(**info, **counts, **validation, physical_checks=len(physical),
                                 proof_lookup_us=sum(row['lookup_us'] for row in physical),
                                 replay_us=sum(row['replay_us'] for row in physical)))
                checks.append(dict(**info, **result))
            print(policy, case, goal, len(modes), flush=True)
    for name, table in [('builds', builds), ('work', work), ('qualification', checks),
                        ('allocations', probes)]:
        measure.save(HERE / (name + '.csv'), table)


def timings(root):
    times, samples = [], []
    for p in 'SE':
        for mode in MODES:
            if mode in ('Off', 'Shadow'):
                continue
            pair = (p + 'Off', p + mode)
            key = '-'.join(pair)
            data = list(rows(root / (key + '.controls.csv')))
            full = mode == QUALIFIED
            if full:
                data.extend(rows(root / (key + '.matrix.csv')))
            selected = list(measure.jobs(root, full))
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
    measure.save(HERE / 'samples.csv', samples)
    measure.save(HERE / 'times.csv', times)


if __name__ == '__main__':
    {'audit': audit, 'timings': timings}[sys.argv[1]](*map(Path, sys.argv[2:]))
