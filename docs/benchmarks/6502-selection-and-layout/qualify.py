"""Publish paired samples, standalone work, selection differences and VM gates."""
from collections import Counter
import csv
from pathlib import Path
import re
from statistics import median
import sys

from compare import compare, dump, jobs, manifest, matrix, read, summarize


def rows(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def replay(out, case):
    log = (out/'vm.log').read_text()
    passed = 'test result: ok. 1 passed' in log
    if case == 'robot-full':
        m = re.search(r'full play=(\d+) draw=(\d+) state=(\[.*\])', log)
        if not passed:
            assert 'did not reach' in log
            return False, {}, 'sample not reached', ''
        return True, dict(play=int(m[1]), draw=int(m[2])), m[3], 'SP restored'
    if case == 'robot-standalone':
        frames = re.findall(r'actors=(\w+) xex=\d+ play=(\d+) draw=(\d+) peak=(\d+)', log)
        assert [f[0] for f in frames] == ['false', 'true']
        assert passed or 'practice XEX grew' in log
        cycles = {name+key: int(n) for flag, *counts in frames
                  for name in ['four_' if flag == 'true' else 'empty_']
                  for key, n in zip(('play','draw','peak'), counts, strict=True)}
        return passed, cycles, 'tick, robot, remaining, score and composite pixels', 'SP restored'
    assert passed and case == 'tn-standalone'
    def collect(pattern, count):
        values = list(map(int, re.findall(pattern, log)))
        assert len(values) == count
        return values
    swap = collect(r'SwapWin (\d+)', 2)
    assert swap[0] == swap[1]
    short, long = collect(r'Copy (\d+)', 2)
    return True, dict(directory=collect(r'64 files (\d+)', 1)[0], swap=swap[0],
                      copy1=short, copy2=long), 'directory, panel, copy and menus', (
        'InitPanels peak stack %d' % collect(r'peak stack (\d+)', 1)[0])


def report(work):
    results, callers, changes, samples, timers = [], [], [], [], []
    for pair in ('R-B', 'B-C', 'R-C'):
        for row in rows(work/(pair+'.csv')):
            samples.append(dict(pair=pair, **row))
    builds = ('R', 'B', 'C')
    allocations = {}
    for build in builds:
        for record in rows(work/build/'allocations.csv'):
            allocations[build, record['goal'], record['case']] = record
        for record in rows(work/build/'callers.csv'):
            callers.append(dict(build=build, **record))
    for case, goal, _ in jobs(work, True):
        pair = {}
        for build in builds:
            out = work/build/goal/case
            item = summarize(out)
            pair[build] = item
            w = Counter(manifest(out)['work'])
            assert item['occupied_end']
            if build != 'R':
                assert not w['sizing_walks'] and not w['layout_solves']
                assert w['plan_form_passes'] == w['plan_layout_solves']
            if build == 'C':
                assert w['budget_admissions'] <= 1
                for site in ('materializations','plan_layout_solves','byte_encodings'):
                    assert 1 <= w[site] <= 1 + w['budget_admissions']
            passed, cycles, behavior, abi = replay(out, case)
            item['policy'] = dict(xex=item['hashes']['xex'], occupied_end=item['occupied_end'],
                                  proofs_passed=passed, cycles=cycles, behavior=behavior, abi=abi)
            dump(out/'policy.json', item['policy'])
            alloc = allocations[build, goal, case]
            results.append(dict(case=case, goal=goal, build=build, xex=item['size'],
                                end=hex(item['occupied_end']), sha256=item['hashes']['xex'],
                                **{k: alloc[k] for k in ('requests','bytes','resizes','peak')},
                                **{k: w[k] for k in ('materializations','routines_lowered',
                                   'layout_solves','plan_layout_solves','sizing_walks','byte_encodings',
                                   'plan_form_passes','plan_layout_iterations','plan_region_visits',
                                   'plan_reselected_blocks','plan_reuses','budget_admissions',
                                   'budget_denials')}, vm='pass' if passed else 'fail',
                                cycles=' '.join(f'{k}={v}' for k,v in cycles.items())))
            for label in ('R-B', 'B-C', 'R-C'):
                if build not in label:
                    continue
                group = [r for r in samples if (r['case'],r['goal'],r['pair'],r['build'])
                         == (case,goal,label,build)]
                assert len(group) in (3,6)
                times = [float(r['wall_s']) for r in group]
                timers.append(dict(case=case,goal=goal,pair=label,build=build,samples=len(group),
                                   minimum=min(times),median=median(times),maximum=max(times),
                                   max_rss_kib=max(int(r['rss_kib']) for r in group)))
        assert not compare(pair['R'],pair['B'],'measurement')['errors']
        assert pair['R']['policy'] == pair['B']['policy'] and pair['B']['policy']['proofs_passed']
        diff = compare(pair['B'],pair['C'],'policy')
        dump(work/'C'/goal/case/'differences.json',diff)
        kinds = Counter(k.rsplit('/',1)[0] for k in diff['changed'])
        for kind,n in sorted(kinds.items()):
            changes.append(dict(case=case,goal=goal,selector=kind,changed_records=n))
    for name, data in [('qualification',results), ('by-caller',callers), ('changes',changes),
                       ('paired',samples), ('durations',timers)]:
        matrix.write(work/(name+'.csv'), data)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('run with assertions enabled')
    report(Path(sys.argv[1]))
