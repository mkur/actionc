"""Publish paired observations. Keep warm-ups and retries distinct from the medians."""
import json
from pathlib import Path
import sys

from run import rows, summarize
from workload import CASES, HERE, compare, jobs, matrix


def controls(work, stem):
    """Publish one result per standalone job only after both builds agree."""
    assert stem.startswith('A')
    pair = stem[:2]
    totals = rows(work/(stem+'-counts.jsonl'))
    results = []
    for case, goal, _ in jobs(work, True):
        group = [r for r in totals if r['case'] == case and r['goal'] == goal]
        assert [r['build'] for r in group] == list(pair)
        a, b = group
        assert {k for k in a.keys() | b.keys() if a.get(k) != b.get(k)} == {'build'}
        for suffix in ('.xex', '.asm', '.log', '.events.json'):
            compare(work, pair[1], case, goal, suffix)
        base = work/'A'/goal
        events = json.loads((base/(case+'.events.json')).read_text())
        xex = base/(case+'.xex')
        assert matrix.digest(xex) == a['sha256']
        results.append(dict(case=case, goal=goal, xex=xex.stat().st_size,
                            materializations=a['materializations'],
                            rewrite_analysis_builds=a['rewrite_analysis_builds'],
                            sha256=a['sha256'], listing=matrix.digest(base/(case+'.asm')),
                            diagnostics=matrix.digest(base/(case+'.log')),
                            decisions=events['decisions']))
    assert len(results) == 9
    return results


def publish(work, pairs):
    timings, totals = [], []
    for stem in pairs:
        pair = stem[:2]
        if stem.endswith('-final'):
            matrix.write(HERE/'controls.csv', controls(work, stem))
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
