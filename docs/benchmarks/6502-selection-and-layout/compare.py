"""Capture standalone selection trials and separate measurement from policy changes."""
import argparse
from collections import Counter
import csv
from hashlib import sha256
import json
from pathlib import Path
import subprocess as sp
import sys
from statistics import median

HERE = Path(__file__).resolve().parent
PERF = HERE.parent / '6502-compiler-performance'
sys.path.insert(0, str(PERF))
from workload import check_bytes, dump, jobs, matrix, run


def capture(work, label, final):
    build = work / label
    for case, goal, args in jobs(work, final):
        out = build / goal / case
        capture_case(build, out, args, matrix.digest(work/'inputs.csv'))


def capture_case(build, out, args, inputs):
    out.mkdir(parents=True)
    result = run([build/'actionc', *args, '--listing', out/'listing', '-o', out/'xex'],
                 stderr=sp.PIPE)
    (out/'diagnostics').write_bytes(result.stderr)
    cmd = [build/'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
           *args[2:], '--trace-mir6502', out/'trace', '--trace-routine', 'r0',
           '--trace-max-bytes', str(512 << 20), '--emit-load']
    result = run(cmd, stdout=sp.PIPE, stderr=sp.PIPE)
    check_bytes(result.stdout, out/'xex')
    (out/'trace.log').write_bytes(result.stderr)
    dump(out/'input.json', dict(args=args, inputs=inputs))


def artifacts(work, label, final):
    build = work/label
    run(['rustc', '--edition=2024', '-O', HERE/'artifacts.rs',
         '-L', f'dependency={work}/target-{label}/release/deps',
         '--extern', f'actionc={build}/libactionc.rlib', '-o', build/'artifacts'])
    for case, goal, args in jobs(work, final):
        run([build/'artifacts', build/goal/case, *args])


def time_pair(work, labels, final, rounds):
    from measure import run_timed
    rows = []
    for case, goal, args in jobs(work, final):
        for reverse in (False, True):
            order = labels[::-1] if reverse else labels
            times = {key: [] for key in labels}
            for n in range(rounds + 1):
                for label in order if n % 2 else order[::-1]:
                    dest = work/label
                    path = dest/'timed.xex'
                    usage = run_timed(dest/'actionc', args, path)
                    check_bytes(path.read_bytes(), dest/goal/case/'xex')
                    if n:
                        times[label].append(usage['wall_s'])
                        rows.append(dict(case=case, goal=goal, build=label,
                                         reverse=int(reverse), round=n, **usage))
            if (all(max(t) <= min(t)*1.05 for t in times.values())
                    and median(times[labels[1]]) <= median(times[labels[0]])*1.02):
                break
    matrix.write(work/('-'.join(labels)+'.csv'), rows)


def read(path):
    return json.loads(path.read_text())


def manifest(out):
    m = read(out/'trace/manifest.json')
    if m['status'] != 'complete' or m['first_omitted_stage'] is not None or m['filter_errors']:
        raise ValueError(f'incomplete trace in {out}')
    return m


def events(out):
    with (out/'trace/events.jsonl').open('rb') as stream:
        for index, line in enumerate(stream):
            event = json.loads(line)
            if event['id'] != index:
                raise ValueError(f'missing event {index} in {out}')
            yield event, line


def decisions(out):
    m = manifest(out)
    counts, reasons = Counter(), Counter()
    legacy = sha256()
    scopes, snapshots = {}, {}
    sequence, positions, plan = [], [], []
    selected = occupied_end = None
    for e, line in events(out):
        k, d, a = e['kind'], e['data'], e['attempt']
        if k == 'attempt-start':
            scopes[a] = d
            if d['stage'] == 'emission':
                reasons[scopes[d['parent']]['purpose']] += 1
        if k == 'snapshot' and 'program_identity' in d:
            snapshots[e['id']] = d['program_identity']
        if e['id'] == m['final_layout'] and k == 'final-layout':
            selected = d['snapshot']
            occupied_end = d.get('occupied_end')
        if k == 'plan-item':
            plan.append(d)
        if k.endswith(('-result', '-selection', '-decision', '-comparison')) or k == 'selection':
            legacy.update(line)
        elif not (k.startswith(('inline-', 'loop-layout-', 'branch-sharing-', 'cross-call-'))
                  or k in ('stage', 'placement-consolidation', 'source-home-inline',
                           'fixed-local-sharing', 'preservation-family', 'row-address-final',
                           'selection-refinement', 'copy-scalar-choice', 'aggregate-layout-fallback',
                           'sargs-link', 'sargs-size', 'sargs-final', 'row-address-link',
                           'outline-discovery', 'outline-sharing', 'constant-byte-product-group')):
            continue
        if k == 'final-artifact-selection':
            if selected != d['snapshot'] or selected != m['final_snapshot']:
                raise ValueError(f'wrong final snapshot in {out}')
            d = dict(program=snapshots[selected])
        key = (k, d.get('selector', d.get('stage')))
        counts[key] += 1
        sequence.append(dict(kind=k, selector=key[1], occurrence=counts[key], data=d))
        positions.append((e['id'], a))
    if (not any(k == 'selection' for k, _ in counts)
            or counts['final-artifact-selection', None] != 1
            or sum(reasons.values()) != m['work']['emission_invocations']):
        raise ValueError(f'incomplete selection history in {out}')
    dump(out/'positions.json', positions)
    dump(out/'decisions.json', sequence)
    return sequence, reasons, legacy.hexdigest(), plan, occupied_end


def summarize(out):
    sequence, reasons, legacy, plan, occupied_end = decisions(out)
    hashes = {name: matrix.digest(out/name) for name in
              ('xex', 'listing', 'output', 'diagnostics', 'trace.log')}
    result = dict(inputs=read(out/'input.json'), hashes=hashes,
                  size=(out/'xex').stat().st_size, work=manifest(out)['work'],
                  emissions=reasons, legacy=legacy, decisions=sequence,
                  plan=plan, occupied_end=occupied_end)
    if (out/'policy.json').exists():
        result['policy'] = read(out/'policy.json')
    return result


def first_difference(before, after):
    for index in range(max(len(before), len(after))):
        if before[index:index+1] != after[index:index+1]:
            return dict(index=index, left=before[index:index+1], right=after[index:index+1])
    return None


def compare(left, right, mode):
    errors = []
    if left['inputs'] != right['inputs']:
        errors.append('inputs')
    artifacts = [k for k, v in left['hashes'].items() if v != right['hashes'][k]]
    errors.extend(k for k in artifacts if mode != 'policy' or k in ('diagnostics', 'trace.log'))
    work = {k: [left['work'].get(k), right['work'].get(k)]
            for k in left['work'].keys() | right['work'].keys()
            if left['work'].get(k) != right['work'].get(k)}
    if mode == 'strict' and (work or left['emissions'] != right['emissions']):
        errors.append('work')
    before, after = left['decisions'], right['decisions']
    first = first_difference(before, after)
    if first and mode != 'policy':
        errors.append('decisions')
    plan_diff = first_difference(left['plan'], right['plan'])
    if mode == 'strict' and plan_diff:
        errors.append('plan')
    policy = []
    if mode == 'policy':
        for item in (left, right):
            evidence = item.get('policy', {})
            if (evidence.get('xex') != item['hashes']['xex']
                    or (item['occupied_end'] is not None
                        and evidence.get('occupied_end') != item['occupied_end'])
                    or evidence.get('proofs_passed') is not True
                    or not evidence.get('behavior') or not evidence.get('abi')
                    or not evidence.get('cycles') or not evidence.get('occupied_end')):
                errors.append('missing or failed policy evidence')
            policy.append(evidence)
        for key in ('behavior', 'abi'):
            if policy[0].get(key) != policy[1].get(key):
                errors.append(key)
    def keyed(seq):
        return {f"{r['kind']}/{r['selector']}/{r['occurrence']}": r['data'] for r in seq}
    a, b = keyed(before), keyed(after)
    return dict(errors=errors, work=work, artifacts=artifacts, first=first,
                first_plan_item=plan_diff,
                bytes=[left['size'], right['size']], policy=policy,
                changed={k: [a.get(k), b.get(k)] for k in a.keys() | b.keys()
                         if a.get(k) != b.get(k)})


def historical(case, goal, r):
    def rows(path):
        with path.open(newline='') as stream:
            return list(csv.DictReader(stream))
    reference = next(row for row in rows(PERF/'controls.csv')
                     if (row['case'], row['goal']) == (case, goal))
    actual = dict(xex=r['size'], decisions=r['legacy'], sha256=r['hashes']['xex'],
                  listing=r['hashes']['listing'], diagnostics=r['hashes']['diagnostics'],
                  **{k: r['work'][k] for k in ('materializations', 'rewrite_analysis_builds')})
    for key, value in actual.items():
        if reference[key] != str(value):
            raise ValueError(f'{case} {goal} differs from H in {key}')


def report(work, labels, final, mode):
    rows, diffs = [], {}
    for case, goal, args in jobs(work, final):
        pair = []
        for label in labels:
            out = work/label/goal/case
            r = summarize(out)
            if r['inputs'] != dict(args=args, inputs=matrix.digest(work/'inputs.csv')):
                raise ValueError(f'stale input in {out}')
            if mode == 'strict':
                historical(case, goal, r)
            pair.append(r)
            counts = r['work']
            rows.append(dict(build=label, case=case, goal=goal, size=r['size'],
                             **{k: counts.get(k, 0) for k in ('materializations', 'pipeline_attempts',
                                                        'emission_invocations', 'inner_emission_probes')},
                             **{k: r['emissions'].get(k, 0) for k in ('cost', 'physical-map',
                                'late-cleanup-cost-and-layout', 'inline-image', 'final-artifact')},
                             decisions=len(r['decisions']), semantic=matrix.digest(out/'decisions.json'),
                             **r['hashes']))
        diffs[f'{goal}/{case}'] = compare(*pair, mode)
    stem = '-'.join(labels) + '-' + mode
    matrix.write(work/(stem+'.csv'), rows)
    dump(work/(stem+'.json'), diffs)
    errors = {k: r['errors'] for k, r in diffs.items() if r['errors']}
    if errors:
        raise SystemExit(f'{errors}, see {stem}.json')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('action', choices=['capture', 'strict', 'measurement', 'policy', 'time'])
    parser.add_argument('labels', nargs='+')
    parser.add_argument('--final', action='store_true')
    parser.add_argument('--rounds', type=int, default=4)
    opt = parser.parse_args()
    work = opt.work
    if not __debug__:
        parser.error('run with assertions enabled')
    if sorted((work/'inputs.csv').read_text().splitlines()) != sorted(
            (HERE.parent/'6502-inline-profitability/inputs.csv').read_text().splitlines()):
        parser.error('historical inputs differ')
    for label in opt.labels:
        build = work/label
        source = read(build/'source.json')
        for name, digest in source['hashes'].items():
            if matrix.digest(build/name) != digest:
                parser.error(f'stale {label}/{name}')
    if opt.action == 'capture':
        for label in opt.labels:
            capture(work, label, opt.final)
            artifacts(work, label, opt.final)
    elif len(opt.labels) != 2 or opt.labels[0] == opt.labels[1]:
        parser.error('specify two distinct builds')
    elif opt.action == 'time':
        time_pair(work, opt.labels, opt.final, opt.rounds)
    else:
        report(work, opt.labels, opt.final, opt.action)


if __name__ == '__main__':
    main()
