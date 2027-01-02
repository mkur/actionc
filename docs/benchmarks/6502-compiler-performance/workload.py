"""Standalone workloads and fixed controls shared by the performance probes."""
import csv
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
MATRIX = HERE.parent / '6502-bounded-selection'
sys.path.insert(0, str(MATRIX))
import matrix

CASES = ('robot-full', 'tn-standalone')
FINAL = (*CASES, 'robot-standalone')


def dump(path, values):
    path.write_text(json.dumps(values, indent=2, sort_keys=True) + '\n')


def environment():
    env = os.environ.copy()
    for key in ('MallocNanoZone', 'ACTIONC_MIR6502_PEEPHOLES'):
        env.pop(key, None)
    return env


def run(cmd, **kwargs):
    return sp.run(cmd, check=True, env=environment(), **kwargs)


def prepare(work):
    work.mkdir(parents=True, exist_ok=True)
    # This generator only writes four sources for the shared input manifest.
    generator = HERE.parent / '6502-address-across-calls'
    run([sys.executable, '-c', f'import sys; sys.path.insert(0, {str(generator)!r}); '
         'from focused import cases; list(cases())', work])
    matrix.write(work/'inputs.csv', matrix.inputs(work))


def jobs(work, final=False):
    with (work/'inputs.csv').open(newline='') as stream:
        assert matrix.inputs(work) == list(csv.DictReader(stream)), 'changed inputs'
    selected = FINAL if final else CASES
    goals = matrix.GOALS if final else ('O2',)
    for case, goal, args in matrix.jobs(work):
        if case in selected and goal in goals:
            assert args[args.index('--runtime') + 1] == 'standalone'
            for opt in ('--listing', '-o'):
                index = args.index(opt)
                del args[index:index+2]
            yield case, goal, args


def check_bytes(actual, reference):
    if actual != reference.read_bytes():
        raise ValueError(f'output differs from {reference}')


def compare(work, label, case, goal, suffix):
    path = Path(goal) / (case + suffix)
    check_bytes((work/label/path).read_bytes(), work/'A'/path)


def images(work, label, final):
    # Existing rows may be reused when broadening the same build to all goals.
    dest = work/label
    binary = dest/'actionc'
    reference = HERE.parent/'6502-inline-profitability'
    with (reference/'images.csv').open(newline='') as stream:
        hashes = {(r['case'], r['goal']): r['sha256']
                  for r in csv.DictReader(stream) if r['build'] == 'C'}
    for case, goal, args in jobs(work, final):
        out = dest/goal
        out.mkdir(exist_ok=True)
        path = out/(case+'.xex')
        listing = out/(case+'.asm')
        fingerprint = dict(compiler=matrix.digest(binary), args=args,
                           inputs=matrix.digest(work/'inputs.csv'))
        stamp = out/(case+'.source.json')
        if not stamp.exists() or json.loads(stamp.read_text()) != fingerprint:
            result = run([binary, *args, '--listing', listing, '-o', path], stderr=sp.PIPE)
            (out/(case+'.log')).write_bytes(result.stderr)
            dump(stamp, fingerprint)
        if matrix.digest(work/'inputs.csv') == matrix.digest(reference/'inputs.csv'):
            assert matrix.digest(path) == hashes[case, goal], (case, goal)
        for suffix in ('.xex', '.asm', '.log'):
            compare(work, label, case, goal, suffix)


def trace(work, label, final):
    for case, goal, args in jobs(work, final):
        out = work/label/goal
        target = out/(case+'.events.json')
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            directory = Path(tmp)/'events'
            cmd = [work/label/'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
                   *args[2:], '--trace-mir6502', directory, '--trace-routine', 'r0',
                   '--trace-max-bytes', str(512 << 20), '--emit-load']
            result = run(cmd, stdout=sp.PIPE, stderr=sp.PIPE)
            check_bytes(result.stdout, work/'A'/goal/(case+'.xex'))
            manifest = json.loads((directory/'manifest.json').read_text())
            assert manifest['status'] == 'complete', manifest['first_omitted_stage']
            # The routine filter limits detailed snapshots. Selector events apply
            # to the whole trial. Hash the ordered records without phase timings.
            kinds = {}
            digest = sha256()
            with (directory/'events.jsonl').open('rb') as stream:
                for line in stream:
                    event = json.loads(line)
                    kind = event['kind']
                    if kind.endswith(('-result', '-selection', '-decision', '-comparison')) or kind == 'selection':
                        kinds[kind] = kinds.get(kind, 0) + 1
                        digest.update(line)
            assert kinds.get('selection') and kinds.get('final-artifact-selection') == 1, kinds
            dump(target, dict(counts=kinds, decisions=digest.hexdigest(),
                              diagnostics=sha256(result.stderr).hexdigest()))
            compare(work, label, case, goal, '.events.json')
