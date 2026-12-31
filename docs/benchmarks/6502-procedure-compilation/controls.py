"""Audit captured standalone controls and take independent macOS worker samples."""

import csv
import json
import re
import subprocess as sp
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
OLD = HERE.parent / '6502-whole-program-planning'
sys.path.insert(0, str(OLD))
from report import check_work, runtime

# isort: split
from compare import check_bytes, jobs, matrix, read, summarize
from cpu import symbols
from probes import link
from workload import environment, run

# Assign each sample to the innermost matching scope. Keep unrecognized
# samples separate, including frontend work and diagnostics.
STAGES = {
    'proof': ('::preservation::', '::replay', '::physical::'),
    'verify': ('::verify::', '::verify_program'),
    'callees': ('::known_callees::', '::callee_scope::'),
    'write': ('::encode', '::write_output', '::xex::'),
    'select': ('::select_body', '::emit_op', '::Body::select', '::emit_block'),
    'link': ('::emit::plan::', '::link', '::layout::'),
    'expand': ('::materialize::', '::expand_routines'),
    'plan': ('::selection::', '::parameter_homes::', '::preparation::'),
    'clone': ('::clone', '::to_vec'),
}


def classify(path, names):
    graph = path.read_text().split(': actionc\n', 1)[1].split('Total number in stack')[0]
    stack, counts = [], Counter()
    for prefix, samples, symbol, lib in re.findall(
        r'^([ +!|:]*)(\d+) (\S+)  \(in ([^)]+)\)', graph, re.MULTILINE
    ):
        depth = (len(prefix) - 6) // 2
        if not 0 <= depth <= len(stack):
            raise ValueError('incomplete sample stack')
        del stack[depth:]
        if stack and stack[-1]:
            counts[stack[-1]] -= int(samples)
        frame = names.get(symbol, symbol) if lib == 'actionc' else ''
        stage = stack[-1] if stack else None
        if frame == 'actionc::cli::run_compiler':
            stage = 'other'
        if stage:
            stage = next(
                (k for k, patterns in STAGES.items() if any(p in frame for p in patterns)), stage
            )
            counts[stage] += int(samples)
        stack.append(stage)
    if not counts or min(counts.values()) < 0:
        raise ValueError('invalid CPU profile')
    return dict(samples=counts.total(), **{k: counts[k] for k in (*STAGES, 'other')})


def profile(work, label):
    folder = work / label
    compiler = folder / 'actionc'
    names = symbols(compiler)
    link(folder, work / ('target-' + label) / 'release/deps', 'alloc')
    rows = []
    for case, goal, args in jobs(work):
        capture = folder / goal / case
        raw, output = folder / (case + '.sample'), folder / 'probe.xex'
        with sp.Popen([compiler, *args, '-o', output], env=environment()) as child:
            run(['sample', str(child.pid), '30', '1', '-file', raw])
            if child.wait():
                raise ValueError('profiled compilation failed')
        check_bytes(output.read_bytes(), capture / 'xex')
        allocation = run([folder / 'alloc', *args, '-o', output], capture_output=True)
        check_bytes(output.read_bytes(), capture / 'xex')
        check_bytes(allocation.stderr, capture / 'diagnostics')
        stats = json.loads(allocation.stdout)
        rows.append(
            dict(
                build=label,
                case=case,
                **classify(raw, names),
                **{k: stats[k] for k in ('requests', 'bytes', 'peak')},
            )
        )
    matrix.write(folder / 'profile.csv', rows)


def audit(work, previous):
    rows = []
    with (OLD / 'qualification.csv').open(newline='') as stream:
        controls = {
            (r['build'], r['case']): r
            for r in csv.DictReader(stream)
            if r['goal'] == 'O2' and r['pair'] == 'B-Priority'
        }
    for label in ('B', 'Priority'):
        folder = work / label
        source = read(folder / 'source.json')
        for file, digest in source['hashes'].items():
            if matrix.digest(folder / file) != digest:
                raise ValueError(f'changed {file}')
        for case, goal, args in jobs(work):
            dest = folder / goal / case
            ref = previous / label / goal / case
            row = controls[label, case]
            actual, baseline = summarize(dest), summarize(ref)
            if actual['inputs'] != {'args': args, 'inputs': matrix.digest(work / 'inputs.csv')}:
                raise ValueError(f'wrong input for {dest}')
            for field in ('inputs', 'hashes', 'decisions', 'occupied_end'):
                if actual[field] != baseline[field]:
                    raise ValueError(f'{field} mismatch for {dest}')
            vm = runtime(dest, case)
            counts = actual['work']
            check_work(counts, label != 'B')
            metrics = {
                k: counts.get(k, 0)
                for k in (
                    'materializations',
                    'plan_form_passes',
                    'plan_layout_solves',
                    'byte_encodings',
                    'sizing_walks',
                )
            }
            if (
                vm[0] != 'pass'
                or runtime(ref, case) != vm
                or actual['hashes']['xex'] != row['sha256']
                or any(v != int(row[k]) for k, v in metrics.items())
            ):
                raise ValueError(f'control mismatch for {dest}')
            rows.append(
                dict(
                    build=label,
                    case=case,
                    revision=source['revision'],
                    compiler=source['hashes']['actionc'],
                    emitter=source['hashes']['actionc-emit'],
                    inputs=actual['inputs']['inputs'],
                    xex=actual['size'],
                    sha256=row['sha256'],
                    decisions=len(actual['decisions']),
                    vm=vm[0],
                    cycles=row['cycles'],
                    **metrics,
                )
            )
    matrix.write(work / 'controls.csv', rows)


if __name__ == '__main__':
    root, command, argument = sys.argv[1:]
    if command == 'audit':
        audit(Path(root), Path(argument))
    elif command == 'profile':
        profile(Path(root), argument)
    else:
        raise ValueError(command)
