"""Publish paired observations. Keep warm-ups and retries distinct from the medians."""
import json
from pathlib import Path
import sys

from run import rows, summarize
from workload import CASES, HERE, matrix


def publish(work, pairs):
    timings, totals = [], []
    for stem in pairs:
        pair = stem[:2]
        for path in [work/(stem+'.jsonl'), *sorted(work.glob(stem+'-*-repeat.jsonl'))]:
            order = pair if path.stem == stem else pair[::-1]
            for row in summarize(rows(path), order):
                timings.append(dict(run=path.stem, **row))
    for label in dict.fromkeys(''.join(stem[:2] for stem in pairs)):
        for case in CASES:
            dest = work/label
            def load(kind):
                return json.loads((dest/f'{case}.{kind}.json').read_text())
            counts = load('work')
            events = json.loads((dest/'O2'/(case+'.events.json')).read_text())
            allocations = load('alloc')
            totals.append(dict(build=label, case=case, requests=allocations['requests'],
                               bytes=allocations['bytes'], peak_live=allocations['peak'],
                               summary_bytes=counts['sizes'][0], memory_bytes=counts['sizes'][3],
                               decisions=events['decisions'], **counts['counts']))
    matrix.write(HERE/'timing.csv', timings)
    matrix.write(HERE/'work.csv', totals)


if __name__ == '__main__':
    publish(Path(sys.argv[1]), sys.argv[2:])
