"""Reconcile each inherited selector measurement with the emission it replaced."""
from collections import Counter
import csv
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-selector-reuse'))
from compare import inspect
from run import corpus, digest

STAGES = {
    'RegisterCopies': 'register_copies', 'PointerRetention': 'pointer_retention',
    'PointerPromotion': 'pointer-promotion', 'ArgumentStaging': 'argument_staging',
    'PointerBytePlusOne': 'pointer_byte_plus_one', 'PointerLoadSharing': 'pointer_load_sharing',
    'ArgumentXForwarding': 'argument_staging/x_forwarding', 'WordLoadSharing': 'word_load_sharing',
    'CheckedRanges': 'pointer_retention/checked_ranges',
}


def ledger(path, checks):
    shadow = None
    for line in path.read_text().splitlines():
        if not line.startswith('audit '):
            continue
        event = line[6:]
        if event.startswith('begin '):
            assert shadow is None
            shadow = event.split()[1]
        elif event.startswith('checked '):
            assert event == 'checked ' + shadow
            checks[shadow] += 1
            shadow = None
        elif shadow is None:
            yield event
    assert shadow is None


def requests(root, case, spec):
    before = list(ledger(root/'probe-base'/(case+'.audit'), Counter()))
    after = list(ledger(root/'probe-two'/(case+'.audit'), Counter()))
    checks = Counter()
    assert after == list(ledger(root/'probe-two'/(case+'.recheck'), checks))
    # Align the streams, allowing only each first inherited request to replace
    # a single successful emission with no intervening verifier invocation.
    saved = {}
    trial = emission = i = 0
    family = ''
    for event in after:
        if event == 'trial':
            trial += 1
        elif event.startswith('start '):
            assert not family
            family = event.split()[1]
        elif event == 'end':
            assert family
            family = ''
        elif event == 'emission_invocations':
            emission += 1
        if not event.endswith(' inherited'):
            assert before[i] == event, (case, i, before[i], event)
            i += 1
            continue
        assert trial and family in STAGES
        assert event == f"request {int(spec['origin'], 16)} baseline inherited"
        assert before[i] == event.replace(' inherited', ' miss')
        assert before[i+1] == 'emission_invocations'
        emission += 1
        i += 2
        start = i
        while before[i] == 'inner_emission_probes':
            i += 1
        assert i > start and before[i] == 'finalized'
        saved[emission] = (trial, family, i - start)
        i += 1
    assert i == len(before) and not family and trial
    assert len(saved) == checks['layout']
    assert emission == before.count('emission_invocations')
    return before, after, saved, checks


def journal(path, saved):
    # Retain all request wrappers. Delete only the two events of each
    # identified selector emission, then rebase links into the surviving log.
    ids = {}
    attempts = {0: 0}
    stages = {}
    emission = 0
    skipping = None
    for line in path.open():
        e = json.loads(line)
        key, kind, data = e['attempt'], e['kind'], e['data']
        if skipping is not None:
            assert key == skipping and kind == 'attempt-end'
            assert data == {'scope': 'emission', 'status': 'completed'}
            skipping = None
            continue
        if kind == 'attempt-start':
            parent = data['parent']
            stage = data['stage']
            stages[key] = (stage, parent)
            if stage == 'emission':
                emission += 1
                if emission in saved:
                    owner = parent
                    if stages[owner][0] == 'emission-request':
                        owner = stages[owner][1]
                    assert stages[owner][0] == STAGES[saved[emission][1]], (path, emission, stages[owner])
                    skipping = key
                    continue
            data['parent'] = attempts[parent]
            attempts[key] = len(attempts)
        if data.get('equivalent_source_snapshots') is not None:
            data['equivalent_source_snapshots'] = [ids[x] for x in data['equivalent_source_snapshots']]
        for field in ('from_snapshot', 'to_snapshot', 'snapshot', 'returned_snapshot', 'selection_event'):
            if data.get(field) is not None:
                data[field] = ids[data[field]]
        if data.get('mir_file'):
            data['mir_file'] = digest(path.parent/data['mir_file'])
        ids[e['id']] = len(ids)
        yield attempts[key], kind, data
    assert skipping is None and emission >= max(saved, default=0)


def reports(root, case):
    # This corpus reports intact batches once in each aggregate and routine.
    key = 'word-load-sharing-additional-emissions'
    old, new = [(root/v/(case+'.report')).read_text() for v in ('base', 'two')]
    batches = old.count('    ' + key + ': 2\n')
    assert old.count(key) == batches and batches % 2 == 0
    assert old.replace(key + ': 2\n', key + ': 1\n') == new, case
    return batches // 2


def release(root, case, spec, handoffs):
    before, after, saved, checks = requests(root, case, spec)
    versions = ('base', 'one', 'two')
    artifacts = []
    journals = []
    for version, log in zip(versions, (before, before, after), strict=True):
        directory = root/version
        row, (emissions, probes) = inspect(directory, case, spec, False)
        artifacts.append(row)
        journals.append(directory/'cases'/case/'release-trace0/trace/events.jsonl')
        assert (emissions, probes, row[0]['maps']) == tuple(log.count(name) for name in
                ('emission_invocations', 'inner_emission_probes', 'source_storage_inventory_builds'))
    assert artifacts[0] == artifacts[1] == artifacts[2], case
    control, first, final = journals
    assert digest(control) == digest(first)
    for i, (a, b) in enumerate(zip(journal(control, saved), journal(final, {}), strict=True)):
        assert a == b, (case, i, a, b)
    for number, (trial, family, probes) in saved.items():
        handoffs.writerow([case, trial, family, number, probes])
    row = artifacts[0][0]
    row.update(control=before.count('emission_invocations'), final=after.count('emission_invocations'),
               control_probes=before.count('inner_emission_probes'), final_probes=after.count('inner_emission_probes'),
               verified=sum(x.startswith('verify PreEmission true ') for x in after),
               inherited=checks['layout'], local=sum(x.endswith(' local') for x in after),
               fresh_maps=checks['physical_memory'], protected=checks['protected_memory'],
               fresh_costs=checks['cost'], reported_batches=reports(root, case),
               control_journal=digest(control), final_journal=digest(final))
    assert row['control'] - row['final'] == len(saved)
    assert row['control_probes'] - row['final_probes'] == sum(r[2] for r in saved.values())
    return row


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    root = Path(sys.argv[1]).resolve()
    with (root/'handoffs.csv').open('w') as stream:
        handoffs = csv.writer(stream, lineterminator='\n')
        handoffs.writerow(['case', 'trial', 'selector', 'control_emission', 'probes'])
        writer = None
        for case, spec in corpus().items():
            row = release(root, case, spec, handoffs)
            if writer is None:
                writer = csv.DictWriter(sys.stdout, fieldnames=row, lineterminator='\n')
                writer.writeheader()
            writer.writerow(row)
