"""Reconcile verifier calls, inherited successes, raw journals and release outputs."""
import csv
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-selector-reuse'))
from compare import inspect
from run import PRIMARY, corpus, digest

SLICES = ('base', 's1', 'one', 's3', 's4', 'two')


def calls(root, name):
    with (root / (name + '.csv')).open() as stream:
        return list(csv.DictReader(stream))


def check_transfers(control, rows):
    assert all(r['event'] == 'call' for r in control)
    assert all(r['event'] in ('call', 'inherited') for r in rows)
    # Substituting a hit for an actual check is the only permitted difference.
    assert [dict(r, event='call') for r in rows] == control
    for r in rows:
        if r['event'] == 'inherited':
            assert r['trial'] and r['selector'] and r['role'] == 'baseline'
            assert r['phase'] == 'PreEmission' and r['bound'] == 'true'


def bound(r):
    return r['phase'] == 'PreEmission' and r['bound'] == 'true'


def stages(root, baseline):
    reference = [r for case in PRIMARY for r in baseline if r['case'] == case]
    ledgers = [calls(root, v+'-calls') for v in SLICES]
    for rows in ledgers:
        check_transfers(reference, rows)
    with (root/'handoffs.csv').open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'trial', 'selector', 'role', *SLICES])
        for group in zip(*ledgers, strict=True):
            r = group[0]
            if bound(r):
                writer.writerow([r['case'], r['trial'], r['selector'], r['role'],
                                 *(x['event'] for x in group)])


def release(root, case, spec):
    common = None
    for version in ('base', 'one', 'two'):
        directory = root/version
        trace = directory/'cases'/case/'release-trace0/trace'
        row, counts = inspect(directory, case, spec, False)
        work = json.loads((trace/'manifest.json').read_text())['work']
        journal = digest(trace/'events.jsonl')
        if common is None:
            common = row, counts, work, journal
        assert common == (row, counts, work, journal), (case, version)
    result = row[0]
    result.update(emissions=counts[0], probes=counts[1], raw_journal=journal)
    return result


def main(root):
    baseline, selected = calls(root, 'base-all'), calls(root, 'two-all')
    check_transfers(baseline, selected)
    assert selected == calls(root, 'recheck-all')
    assert set(r['case'] for r in selected) == set(corpus())
    stages(root, baseline)
    writer = None
    for case, spec in corpus().items():
        row = release(root, case, spec)
        entries = [r for r in selected if r['case'] == case]
        pre = [r for r in entries if bound(r)]
        row.update(before=len(pre), after=sum(r['event'] == 'call' for r in pre),
                   inherited=sum(r['event'] == 'inherited' for r in pre),
                   outside_selectors=sum(not r['selector'] for r in pre),
                   other_checks=len(entries) - len(pre))
        if writer is None:
            writer = csv.DictWriter(sys.stdout, fieldnames=row, lineterminator='\n')
            writer.writeheader()
        writer.writerow(row)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    main(Path(sys.argv[1]).resolve())
