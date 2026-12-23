"""Reconcile per-path scopes, equality events, wall/CPU controls and cost probes."""
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
from statistics import median
import sys
from measure import PRIMARY

POLICIES = {'rewrite', 'homes', 'residence', 'flags'}
PROOFS = {'verify_relocation', 'physical_check', 'check_entering_homes', 'verify_at'}


def trial(path):
    if 'resume_products' in path:
        return 'products'
    stage = next((x for x in path if x.startswith('placement/')), None)
    if stage:
        return stage.split('/')[1]
    if 'select_output' in path:
        return 'placement planning'
    if 'generate_output_impl' in path:
        return 'initial'
    return 'outside backend'


def category(path):
    # The first matching category owns this node's self time.
    for key in ('homes', 'rewrite', 'residence', 'flags', 'verify', 'populate_physical_memory',
                'emit_with_layout', 'measure_selector'):
        if key in path:
            return 'emit_with_layout' if key == 'measure_selector' else key
    if any(x.startswith('clone/') for x in path):
        return 'clone'
    if 'value_query' in path:
        return 'value_query'
    if 'value_flow' in path:
        return 'value_flow'
    if 'reaching' in path:
        return 'reaching'
    for stage in ('pre', 'post'):
        if stage + '_snapshot' in path or any(x.startswith(stage + '_field/') for x in path):
            return stage + '_facts'
        if stage + '_driver' in path:
            return stage + '_driver'
    if PROOFS.intersection(path):
        return 'placement checks'
    if trial(path) == 'placement planning' or 'place_at' in path:
        return 'placement planning'
    if 'validate' in path:
        return 'preservation'
    if 'cleanup' in path:
        return 'cleanup'
    if 'materialize_core' in path:
        return 'other core'
    if 'generate_output_impl' in path:
        return 'other backend'
    return 'outside backend'


def repeats(events, paths):
    # Each request contributes to at most one subgroup in the late table.
    seen, late = defaultdict(set), defaultdict(set)
    previous, current = {}, set()
    last_home = None
    last_routine = {}
    for i, key, ident, ns in events:
        path = paths[i]
        stage, name = trial(path), path[-1]
        if key == 'before':
            current = set()
            selected = previous.get(stage, (None, set()))
            if selected[0] is not None:
                assert ident == selected[0]
            continue
        if key == 'after':
            previous[stage] = ident, current
            continue
        if key == 'witness':
            continue
        assert name in POLICIES | {'reaching', 'verify'}
        request = key, ident
        if name == 'homes':
            yield 'homes/consecutive', request == last_home, ns
            last_home = request
        elif name == 'reaching':
            yield 'reaching/previous for routine', last_routine.get(key) == ident, ns
            last_routine[key] = ident
        yield name, request in seen[name], ns
        seen[name].add(request)
        if name != 'rewrite' or not {'finish_materialization', 'finish_emission_preparation'}.intersection(path):
            continue
        hit = request in late[stage]
        late[stage].add(request)
        yield 'late', hit, ns
        if 'validate' in path:
            owner = 'replay'
        elif 'cleanup' in path:
            owner = 'cleanup'
        else:
            assert any(x.startswith('selector/') for x in path)
            if ident == selected[0] and request in selected[1] and request not in current:
                assert hit
                owner = 'adjacent'
            else:
                owner = 'other selector'
            current.add(request)
        yield 'late/' + owner, hit, ns


def summarize(out, case):
    runs = [json.loads((out / f'{case}-{suffix}.json').read_text())
            for suffix in ['equality', *range(7)]]
    census = runs[0]
    for run in runs[1:]:
        assert [x[:3] for x in run['nodes']] == [x[:3] for x in census['nodes']]
        assert [x[:2] for x in run['events']] == [x[:2] for x in census['events']]
        assert not run['effects']
    results = defaultdict(list)
    for run in runs[2:]:
        paths = [()]
        time, counts, effects = Counter(), Counter(), Counter()
        for i, (parent, name, n, elapsed, children) in enumerate(run['nodes'], 1):
            path = paths[parent] + (name,)
            paths.append(path)
            calls = census['effects'].get(str(i), 0)
            assert elapsed >= children
            for group, label in [('exclusive', category(path)), ('trial', trial(path))]:
                time[group, label] += elapsed - children
                effects[group, label] += calls
            if name in ('materialize_core', 'verify', 'emit_with_layout', 'populate_physical_memory',
                        'homes', 'rewrite', 'finish_materialization'):
                time['by trial', trial(path) + '/' + name] += elapsed
                counts['by trial', trial(path) + '/' + name] += n
            for ancestor in set(path):
                effects['inclusive', ancestor] += calls
            if name in path[:-1]:
                continue
            time['inclusive', name] += elapsed
            counts['inclusive', name] += n
            if name == 'value_query':
                owner = next((x for x in path if x in POLICIES), None)
                if not owner:
                    owner = next((x for x in path if x.startswith('selector/') or x in
                                  ('materialize_core', 'cleanup')), 'other')
                time['queries', owner] += elapsed
                counts['queries', owner] += n
                effects['queries', owner] += calls
        for group in ('exclusive', 'trial'):
            assert sum(t for (g, _), t in time.items() if g == group) == time['inclusive', 'cli']
            assert sum(n for (g, _), n in effects.items() if g == group) == sum(census['effects'].values())
        events = [(i, k, ident, timed[3]) for (i, k, ident, _), timed in zip(census['events'], run['events'])]
        for label, hit, elapsed in repeats(events, paths):
            counts['requests', label] += 1
            if hit:
                counts['hits', label] += 1
                time['hits', label] += elapsed
        for key in time:
            results[key].append((time[key], counts[key], effects[key]))
        for g, label in list(counts):
            if g == 'requests':
                results[g, label].append((time['hits', label], counts[g, label], counts['hits', label]))
    for (group, label), rows in sorted(results.items()):
        durations, counts, extra = zip(*rows)
        assert len(rows) == 6 and len(set(counts)) == len(set(extra)) == 1
        if group == 'hits' or (group == 'inclusive' and label.startswith('run_')):
            continue
        yield [case, group, label, f'{median(durations)/1e6:.3f}', counts[0] or '',
               extra[0] if group not in ('requests', 'by trial') else '', extra[0] if group == 'requests' else '']


def validate_probes(out):
    with (out / 'profile.csv').open() as stream:
        profile = {(r['case'], r['group'], r['scope']): r for r in csv.DictReader(stream)}
    with (out / 'checks.csv').open() as stream:
        checks = list(csv.DictReader(stream))
    for case in PRIMARY:
        selected = defaultdict(list)
        for row in checks:
            if row['case'] == case:
                selected[row['kind']].append([int(x) for x in (row['first'], row['second'], row['third']) if x])
        requests = profile[case, 'requests', 'late']
        summary = selected['summaries/distinct/hits']
        assert len(summary) == int(profile[case, 'inclusive', 'finish_materialization']['calls'])
        assert sum(sum(row) for row in summary) == int(requests['calls'])
        assert sum(row[1] for row in summary) == int(requests['repeats'])
        assert selected['home_hits'] == [[int(profile[case, 'requests', 'homes/consecutive']['repeats'])]]
        (queries, prefix, skipped), = selected['queries/prefix/skipped']
        query = profile[case, 'inclusive', 'value_query']
        assert queries == int(query['calls']) and skipped <= prefix
        assert 3 * prefix == int(query['classifications'])


def pairs(path):
    with path.open() as stream:
        rows = list(csv.DictReader(stream))
    for case in PRIMARY:
        selected = [r for r in rows if r['case'] == case and r['round'] != '0']
        for build in sorted({r['build'] for r in selected}):
            control = [r for r in selected if r['build'] == 'release']
            treated = [r for r in selected if r['build'] == build]
            rounds = {'timing': 6, 'experiments': 5, 'flags': 4}[path.stem]
            assert [int(r['round']) for r in treated] == list(range(1, rounds + 1))
            assert [r['round'] for r in control] == [r['round'] for r in treated]
            def deltas(key):
                return [float(c[key]) - float(t[key]) for c, t in zip(control, treated)]

            wall = deltas('wall_s')
            percent = [100 * value / float(c['wall_s']) for value, c in zip(wall, control)]
            print(case, build,
                  'wall s', round(median(float(r['wall_s']) for r in treated), 5),
                  'CPU s', round(median(float(r['cpu_s']) for r in treated), 5),
                  'paired savings ms', *(round(1000 * x, 2) for x in (median(wall), min(wall), max(wall))),
                  'percent', round(median(percent), 2),
                  'CPU ms saved', round(1000 * median(deltas('cpu_s')), 2),
                  'RSS delta MiB', round(-median(deltas('rss_mib')), 2))
        if path.stem == 'flags':
            baseline = [float(r['wall_s']) for r in selected if r['build'] == 'flags']
            cursor = [float(r['wall_s']) for r in selected if r['build'] == 'flags+cursor']
            print(case, 'cursor after flags, paired ms', round(1000*median(a-b for a,b in zip(baseline, cursor)), 2))


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons need Python assertions enabled')
    out = Path(sys.argv[1]).resolve()
    with (out / 'profile.csv').open('w') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'group', 'scope', 'ms', 'calls', 'classifications', 'repeats'])
        for case in PRIMARY:
            writer.writerows(summarize(out, case))
    if (out/'checks.csv').exists():
        validate_probes(out)
    pairs(out/'timing.csv')
    for filename in ('experiments.csv', 'flags.csv'):
        if (out/filename).exists():
            pairs(out/filename)
