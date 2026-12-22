"""Reconcile production CLI artifacts and linked trace events from two or three builds."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-emission-study'))
from run import corpus, digest


def canonical(path):
    # Remove only measurement attempts. Reattach their children to the
    # surviving owner and translate event IDs, including rollback witnesses.
    attempts = {0: 0}
    omitted = set()
    ids = {}
    count = 0
    for line in path.open():
        e = json.loads(line)
        key, kind, data = e['attempt'], e['kind'], e['data']
        if kind == 'attempt-start':
            parent = attempts[data['parent']]
            if data['stage'] in ('emission-request', 'emission'):
                attempts[key] = parent
                omitted.add(key)
                continue
            data['parent'] = parent
            attempts[key] = len(attempts) - len(omitted)
        if key in omitted and kind == 'attempt-end':
            assert data['scope'] == 'emission' and data['status'] == 'completed'
            continue
        if kind == 'attempt-end' and data.get('equivalent_source_snapshots') is not None:
            data['equivalent_source_snapshots'] = [ids[x] for x in data['equivalent_source_snapshots']]
        for field in ('from_snapshot', 'to_snapshot', 'snapshot', 'returned_snapshot', 'selection_event'):
            if data.get(field) is not None:
                data[field] = ids[data[field]]
        if data.get("mir_file"):
            data["mir_file"] = digest(path.parent / data["mir_file"])
        ids[e['id']] = count
        count += 1
        yield [attempts[key], kind, data]


def inspect(root, case, spec, generate):
    path = root/'cases'/case
    cli = path/'release-ref0'
    trace = path/'release-trace0'
    if generate:
        command = [root/'selected', spec['source'], spec['runtime'], spec['origin'], cli/'image.xex']
        if spec['program'] == 'robot':
            command.append('samples/mr-robot/practice')
        with (path/'result').open('wb') as stream:
            subprocess.run(command, stdout=stream, check=True)
    m = json.loads((trace/'trace/manifest.json').read_text())
    assert m['status'] == 'complete'
    events = hashlib.sha256()
    n = 0
    for e in canonical(trace/'trace/events.jsonl'):
        events.update(json.dumps(e, sort_keys=True, separators=(',', ':')).encode())
        events.update(b'\n')
        n += 1
    work = m['work'].copy()
    counts = [work.pop(k, 0) for k in ('emission_invocations', 'inner_emission_probes')]
    files = [cli/'image.xex', cli/'listing.asm', path/'result', cli/'err', trace/'err', trace/'out']
    identities = [digest(p) for p in files]
    row = dict(case=case, origin=spec['origin'], xex_bytes=files[0].stat().st_size,
               xex=identities[0], listing=identities[1], result=identities[2],
               events=n, event_hash=events.hexdigest(), maps=work.get('source_storage_inventory_builds', 0))
    return (row, identities, work, m['output_identity'], m['output_sizes']), counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('variants', nargs='+')
    parser.add_argument('--generate', action='store_true', help='run selected.rs against each library')
    args = parser.parse_args()
    writer = None
    for case, spec in corpus().items():
        same = None
        row = {}
        for variant in args.variants:
            result, (emissions, probes) = inspect(args.directory/variant, case, spec, args.generate)
            if same is None:
                same = result
                row.update(result[0])
            assert same == result, (case, variant, same[0], result[0])
            row[variant+'_emissions'] = emissions
            row[variant+'_probes'] = probes
        if writer is None:
            writer = csv.DictWriter(sys.stdout, fieldnames=row, lineterminator='\n')
            writer.writeheader()
        writer.writerow(row)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    main()
