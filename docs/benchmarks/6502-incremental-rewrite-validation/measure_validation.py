"""Standalone validation study. Build once per policy, then vary only the proof settings."""
from itertools import combinations
from pathlib import Path
import json
import os
import shutil
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-incremental-callee-analysis'))
from callee_report import jobs, matrix, read
from compare import capture_case, artifacts, check_bytes
from measure import run_timed
from probes import link
from timing import repeat
from evidence import save
from work import audit
from workload import run

MODES = {'Fresh': 'fresh', 'Pointer': 'pointer', 'Shared': 'shared',
         'Both': 'pointer-shared', 'Exact': 'exact', 'Reads': 'reads'}


def configure(label):
    os.environ.pop('ACTIONC_VALIDATION_RUN', None)
    if label[1:] != 'Base':
        os.environ['ACTIONC_VALIDATION_RUN'] = MODES[label[1:]]


def capture(root, label, final, *, configure=configure, base='Exact'):
    configure(label)
    build = root / label
    src = root / (label[0] + base)
    if not build.exists():
        build.mkdir()
        for f in ('actionc', 'actionc-emit', 'libactionc.rlib', 'changes.patch', 'source.json'):
            shutil.copy2(src / f, build / f)
        (root / ('target-' + label)).symlink_to('target-' + src.name, target_is_directory=True)
    for case, goal, args in jobs(root, final):
        out = build / goal / case
        if not out.exists():
            capture_case(build, out, args, matrix.digest(root / 'inputs.csv'))
            audit(out)
    artifacts(root, label, final)


def allocations(root, label, *, configure=configure):
    configure(label)
    build = root / label
    link(build, root / ('target-' + label) / 'release/deps', 'alloc')
    table = []
    for case, goal, args in jobs(root):
        out = build / 'probe.xex'
        result = run([build / 'alloc', *args, '-o', out], capture_output=True)
        check_bytes(out.read_bytes(), build / goal / case / 'xex')
        check_bytes(result.stderr, build / goal / case / 'diagnostics')
        stats = json.loads(result.stdout)
        table.append(dict(build=label, case=case, goal=goal,
                          **{k: v for k, v in stats.items() if k != 'bins'}))
    save(build / 'probe.csv', table)


def repeat_pair(before, after, final):
    # Also recheck small but consistent slowdowns in the qualification matrix.
    return repeat(before, after) or (final and all(a < b for a, b in zip(before, after)))


def timed(root, labels, final, *, configure=configure):
    """Share warm-up and samples between pairs. Repeat noisy pairs in reverse order."""
    from statistics import median
    pairs = list(combinations(labels, 2))
    if not pairs or len(set(labels)) != len(labels):
        raise ValueError('need distinct builds')
    samples = {p: [] for p in pairs}
    for label in labels:
        for name, digest in read(root / label / 'source.json')['hashes'].items():
            if matrix.digest(root / label / name) != digest:
                raise ValueError(f'changed {label} {name}')
    controls = {(c, g) for c, g, _ in jobs(root)}
    for case, goal, args in jobs(root, final):
        if final and (case, goal) in controls:
            continue
        reference = root / labels[0] / goal / case / 'xex'
        for label in labels:
            path = root / label / goal / case
            if read(path / 'input.json') != dict(args=args, inputs=matrix.digest(root / 'inputs.csv')):
                raise ValueError(f'unmatched input {path}')
            check_bytes((path / 'xex').read_bytes(), reference)
        pending = pairs
        for reverse in (0, 1):
            order = [k for k in labels if any(k in p for p in pending)]
            if not order:
                break
            if reverse:
                order.reverse()
            times = {k: [] for k in order}
            for n in range(4):
                for label in order if n % 2 else order[::-1]:
                    configure(label)
                    build = root / label
                    out = build / 'timed.xex'
                    usage = run_timed(build / 'actionc', args, out)
                    check_bytes(out.read_bytes(), reference)
                    if n:
                        times[label].append(usage['wall_s'])
                        row = dict(case=case, goal=goal, build=label, reverse=reverse, round=n, **usage)
                        for pair in pending:
                            if label in pair:
                                samples[pair].append(row)
            pending = [p for p in pending if repeat_pair(times[p[0]], times[p[1]], final)]
            print(case, goal, reverse, {k: round(median(v), 4) for k, v in times.items()}, flush=True)
        for pair, data in samples.items():
            save(root / ('-'.join(pair) + ('.matrix' if final else '.controls') + '.csv'), data)


if __name__ == '__main__':
    work, action, *names = sys.argv[1:]
    root = Path(work)
    if action in ('controls', 'matrix'):
        timed(root, names, action == 'matrix')
    elif action in ('capture', 'full', 'alloc'):
        for label in names:
            if action == 'alloc':
                allocations(root, label)
            else:
                capture(root, label, action == 'full')
    else:
        raise ValueError(action)
