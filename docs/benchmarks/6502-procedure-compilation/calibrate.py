"""Match typed before/after costs within one placement and one compiler request."""

import argparse
import csv
import json
from pathlib import Path


def classify(estimate, actual):
    if actual is None or estimate['unknown']:
        return 'unpriced'
    predicted = estimate['bytes']
    if predicted > 0 >= actual:
        return 'false win'
    if predicted <= 0 < actual:
        return 'missed win'
    return 'exact' if predicted == actual else 'error'


def rows(path):
    manifest = json.loads((path / 'manifest.json').read_text())
    if manifest.get('truncated'):
        raise ValueError('incomplete calibration')
    estimates, observed = {}, {}
    with (path / 'events.jsonl').open() as events:
        for line in events:
            event = json.loads(line)
            bucket = {'procedure-estimate': estimates, 'procedure-price-result': observed}.get(
                event['kind']
            )
            if bucket is None:
                continue
            data = event['data']
            key = data['routine']
            if key in bucket:
                raise ValueError('ambiguous placement revision')
            bucket[key] = data
    if estimates.keys() != observed.keys():
        raise ValueError('different placement inventories')
    for key, est in estimates.items():
        new = observed[key]
        actual = new['bytes']
        yield {
            'routine': key,
            'legacy': est['legacy'],
            'predicted': est['bytes'],
            'static_cycles': est['cycles'],
            'unknown': est['unknown'],
            'actual': actual,
            'error': None if actual is None else est['bytes'] - actual,
            'verdict': classify(est, actual),
            'accepted': new['accepted'],
        }


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('labels', nargs='+')
    args = parser.parse_args()
    records = [
        dict(label=label, goal=p.parent.parent.name, case=p.parent.name, **r)
        for label in args.labels
        for p in sorted((args.work / label).glob('O*/*/trace'))
        for r in rows(p)
    ]
    with (args.work / 'calibration.csv').open('w', newline='') as stream:
        writer = csv.DictWriter(stream, fieldnames=records[0], lineterminator='\n')
        writer.writeheader()
        writer.writerows(records)
