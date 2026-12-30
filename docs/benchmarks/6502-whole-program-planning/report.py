"""Audit one pair of standalone planning runs, including losing policies."""
import argparse
import csv
import json
from pathlib import Path
import re
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-selection-and-layout'))
from compare import compare, jobs, manifest, matrix, summarize
from qualify import replay


def runtime(out, case):
    log = out / 'vm.log'
    if not log.exists():
        return 'missing', {}, '', ''
    text = log.read_text()
    if 'test result: ok. 1 passed' in text:
        passed, cycles, behavior, abi = replay(out, case)
        if not passed:
            raise ValueError(f'inconsistent VM result in {out}')
        return 'pass', cycles, behavior, abi
    cycles = {}
    for flag, play, draw, peak in re.findall(
            r'actors=(true|false) xex=\d+ play=(\d+) draw=(\d+) peak=(\d+)', text):
        for key, value in zip(('play', 'draw', 'peak'), (play, draw, peak)):
            cycles[('four_' if flag == 'true' else 'empty_') + key] = int(value)
    return 'fail', cycles, '', ''


def check_work(work, bounded):
    forms = work.get('plan_form_passes', 0)
    if (forms < 1 or forms != work.get('plan_layout_solves')
            or work.get('sizing_walks') or work.get('inner_emission_probes')
            or work.get('layout_solves')):
        raise ValueError('planned measurement missing or inconsistent')
    if bounded:
        admissions = work.get('budget_admissions', 0)
        if not (0 <= admissions <= 1 and 1 <= work['materializations'] <= 1 + admissions
                and 1 <= work['byte_encodings'] <= forms <= 1 + admissions):
            raise ValueError('work exceeds reserved comparisons')


def compare_pair(left, right, mode):
    if left['inputs'] != right['inputs']:
        raise ValueError('different inputs')
    return compare(left, right, mode)


def rows(path):
    if path.exists():
        with path.open(newline='') as stream:
            return list(csv.DictReader(stream))
    return []


def report(work, labels, final, mode):
    stem = '-'.join(labels)
    timings = rows(work / (stem + '.csv'))
    output, changes = [], {}
    for case, goal, _ in jobs(work, final):
        items = []
        for label in labels:
            base = work / label
            out = base / goal / case
            m = manifest(out)
            counts = m['work']
            policy = m.get('selection_policy', label)
            check_work(counts, policy not in ('B', 'Established', 'Observe'))
            item = summarize(out)
            status, cycles, behavior, abi = runtime(out, case)
            item['policy'] = dict(xex=item['hashes']['xex'], occupied_end=item['occupied_end'],
                                  proofs_passed=status == 'pass', cycles=cycles,
                                  behavior=behavior, abi=abi)
            items.append(item)
            samples = [r for r in timings if (r['case'], r['goal'], r['build']) ==
                       (case, goal, label)]
            alloc = next((r for r in rows(base/'allocations.csv')
                          if (r['case'], r['goal']) == (case, goal)), {})
            data = next(r for r in rows(base/'work.csv')
                        if (r['case'], r['goal']) == (case, goal))
            output.append(dict(case=case, goal=goal, build=label,
                               xex=item['size'], end=hex(item['occupied_end']),
                               sha256=item['hashes']['xex'], vm=status, behavior=behavior, abi=abi,
                               cycles=' '.join(f'{k}={v}' for k, v in cycles.items()),
                               median=median(float(r['wall_s']) for r in samples) if samples else '',
                               rss_kib=max((int(r['rss_kib']) for r in samples), default=''),
                               **{k: alloc.get(k, '') for k in ('requests', 'bytes', 'peak')},
                               **{k: data[k] for k in ('materializations', 'routines_lowered',
                                   'plan_form_passes', 'plan_layout_solves', 'plan_layout_iterations',
                                   'byte_encodings', 'sizing_walks', 'proof_replays', 'fallbacks')}))
            if status == 'fail':
                (out/'failure.log').write_bytes((out/'vm.log').read_bytes())
        diff = compare_pair(*items, mode)
        changes[goal+'/'+case] = {k: diff[k] for k in ('errors','first','artifacts')}
    matrix.write(work/(stem+'-results.csv'), output)
    (work/(stem+'-differences.json')).write_text(json.dumps(changes, indent=2)+'\n')
    return all(not d['errors'] for d in changes.values()) and all(r['vm'] == 'pass' for r in output)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    if not __debug__:
        parser.error('run with assertions enabled')
    parser.add_argument('work', type=Path)
    parser.add_argument('labels', nargs=2)
    parser.add_argument('--final', action='store_true')
    parser.add_argument('--mode', choices=['measurement','policy'], default='policy')
    args = parser.parse_args()
    if not report(args.work, args.labels, args.final, args.mode):
        sys.exit('Unqualified comparison. See results and VM logs.')
