"""Publish comparable standalone trials. Reject unmatched rankings and partial work."""
from pathlib import Path
import csv
import json
import sys

from report import check_work, jobs, manifest, rows

SITES = ('regional_expansions', 'regional_core_measurements', 'regional_core_deferrals',
         'regional_routines', 'regional_blocks', 'regional_ops', 'regional_relinks',
         'regional_exact', 'regional_unknown', 'regional_invalidations', 'regional_acceptances',
         'regional_rejections', 'regional_inline_acceptances', 'regional_placements',
         'comparison_requests', 'budget_admissions', 'budget_denials',
         'plan_relaxation_iterations', 'plan_region_visits', 'plan_reuses',
         'placement_relocation_replays', 'late_cleanup_preservation_replays')


def save(path, data):
    with path.open('w', newline='') as stream:
        writer = csv.DictWriter(stream, fieldnames=list(data[0]), lineterminator='\n')
        writer.writeheader()
        writer.writerows(data)


def journal(out):
    offers, choice, admission = [], [], []
    with (out / 'trace/events.jsonl').open() as stream:
        for line in stream:
            if not any(token in line for token in ('"comparison-', '"proposal"')):
                continue
            event = json.loads(line)
            data = event['data']
            if event['kind'] == 'comparison-request':
                offers.append(data)
            if event['kind'] == 'comparison-choice':
                choice.append(data['edit'])
            if event['kind'] == 'proposal' and data['outcome'] == 'reserved':
                admission.append(data['edit'])
    if len(choice) != 1 or len(admission) > 1 or (admission and choice != admission):
        raise ValueError(f'choice and reservation disagree in {out}')
    return offers, choice[0], next(iter(admission), '')


def inventory(work, directory):
    visits, estimates = [], []
    for case, goal, _ in jobs(work, True):
        previous = None
        for label in ('Priority', 'Goal'):
            out = work / label / goal / case
            m = manifest(out)
            if m.get('selection_policy') != label:
                raise ValueError(f'wrong policy in {out}')
            counts = m['work']
            check_work(counts, True)
            offers, choice, admission = journal(out)
            if previous is not None and offers != previous:
                raise ValueError(f'different inventories in {out}')
            if previous is None:
                for index, offer in enumerate(offers):
                    estimates.append(dict(case=case, goal=goal, order=index,
                                          **{**offer, 'sites': ' '.join(map(str, offer['sites']))}))
            previous = offers
            if (len(offers) != counts.get('comparison_requests', 0)
                    or int(bool(admission)) != counts.get('budget_admissions', 0)):
                raise ValueError(f'unreconciled admissions in {out}')
            visits.append(dict(case=case, goal=goal, build=label,
                               offers=' '.join(x['edit'] for x in offers), choice=choice,
                               admission=admission, **{k: counts.get(k, 0) for k in SITES}))
    save(directory / 'visits.csv', visits)
    save(directory / 'estimates.csv', estimates)
    save(directory / 'solves.csv', [
        dict(build=label, case=r['case'], goal=r['goal'], caller=r['caller'], reason=r['reason'],
             solves=r['plan_layout_solves'], encodings=r['byte_encodings'])
        for label in ('B', 'Priority', 'Goal') for r in rows(work/label/'callers.csv')
        if int(r['plan_layout_solves']) or int(r['byte_encodings'])])


def publish(work, directory):
    directory.mkdir(exist_ok=True)
    inventory(work, directory)
    trials, samples, differences = [], [], {}
    for pair in ('B-Priority', 'B-Goal', 'Priority-Goal'):
        paired = rows(work / (pair + '.csv'))
        results = rows(work / (pair + '-results.csv'))
        if len(results) != 18 or not all(r['median'] and r['peak'] for r in results):
            raise ValueError(f'missing timing or allocation evidence for {pair}')
        trials.extend(dict(pair=pair, **item) for item in results)
        samples.extend(dict(pair=pair, **item) for item in paired)
        differences[pair] = json.loads((work / (pair + '-differences.json')).read_text())
    save(directory / 'qualification.csv', trials)
    save(directory / 'paired.csv', samples)
    (directory / 'differences.json').write_text(json.dumps(differences, indent=2) + '\n')


if __name__ == '__main__':
    publish(Path(sys.argv[1]), Path(sys.argv[2]))
