"""Run from the repository root with the prebuilt release binaries."""
import argparse
import json
from pathlib import Path
import platform
from statistics import median
import subprocess as sp
import sys
import tempfile

from workload import CASES, FINAL, MATRIX, check_bytes, dump, images, jobs, matrix, prepare, run, trace


def process(work, pair, cases, goals, path, counts=False):
    cmd = [sys.executable, MATRIX/'measure.py', work, '--builds', pair, '--cases', *cases,
           '--goals', *goals, '--rounds', '3', '--control', work/'A', '--output', path]
    if counts:
        cmd.append('--counts')
    run(cmd)
    return rows(path)


def rows(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def summarize(records, pair):
    results = []
    for case, goal in dict.fromkeys((r['case'], r['goal']) for r in records):
        group = [r for r in records if (r['case'], r['goal']) == (case, goal)]
        assert [r['build'] for r in group] == list(pair+pair[::-1]+pair+pair[::-1])
        for build in pair:
            measured = [r for r in group if r['round'] and r['build'] == build]
            times = [r['wall_s'] for r in measured]
            results.append(dict(case=case, goal=goal, build=build, seconds=median(times),
                                low=min(times), high=max(times),
                                cpu=median(r['cpu_s'] for r in measured),
                                rss_kib=max(r['rss_kib'] for r in measured)))
    return results


def compare(work, pair, final):
    cases, goals = (FINAL, matrix.GOALS) if final else (CASES, ['O2'])
    stem = pair + ('-final' if final else '')
    for label in pair:
        images(work, label, final)
        trace(work, label, final)
    counts = process(work, pair, cases, goals, work/(stem+'-counts.jsonl'), True)
    for a, b in zip(counts[::2], counts[1::2], strict=True):
        if pair == 'AB':
            assert {k for k in a.keys()|b.keys() if a.get(k) != b.get(k)} == {'build'}
    result = summarize(process(work, pair, cases, goals, work/(stem+'.jsonl')), pair)
    repeats = []
    for a, b in zip(result[::2], result[1::2], strict=True):
        if b['seconds'] > 1.02*a['seconds'] or any(r['high'] > 1.05*r['low'] for r in (a,b)):
            path = work/f"{stem}-{a['case']}-{a['goal']}-repeat.jsonl"
            more = process(work, pair[::-1], [a['case']], [a['goal']], path)
            repeats.extend(summarize(more, pair[::-1]))
    dump(work/(stem+'-summary.json'), dict(first=result, repeats=repeats))


def identify(work, label):
    def read(*args):
        return run(args, stdout=sp.PIPE, text=True).stdout.strip()
    dest = work/label
    diff = run(['git','diff','HEAD','--','src','Cargo.toml','Cargo.lock'], stdout=sp.PIPE).stdout
    (dest/'changes.patch').write_bytes(diff)
    dump(dest/'source.json', dict(revision=read('git','rev-parse','HEAD'),
         rust=read('rustc','-Vv'), platform=platform.platform(), MallocNanoZone=None,
         host=read('sysctl','-n','machdep.cpu.brand_string') if sys.platform=='darwin' else platform.machine(),
         hashes={name:matrix.digest(dest/name) for name in ('actionc','actionc-emit','changes.patch')},
         commands={case:args for case, _, args in jobs(work)}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('action', choices=['prepare','identify','images','trace','compare'])
    parser.add_argument('labels', nargs='?', default='A')
    parser.add_argument('--final', action='store_true')
    opt = parser.parse_args()
    if not __debug__:
        raise RuntimeError('run Python with assertions enabled')
    if opt.action == 'prepare':
        prepare(opt.work)
        with tempfile.TemporaryDirectory(dir=opt.work) as tmp:
            control = Path(tmp)/'control'
            control.write_bytes(b'abc')
            try:
                check_bytes(b'abd', control)
            except ValueError:
                pass
            else:
                raise AssertionError('accepted mismatched output')
    elif opt.action == 'identify':
        identify(opt.work, opt.labels)
    else:
        assert len(opt.labels) == (2 if opt.action == 'compare' else 1)
        dict(images=images, trace=trace, compare=compare)[opt.action](opt.work, opt.labels, opt.final)
