"""Measure four standalone compiler boundaries on the same inputs and executable."""
from collections import Counter
import csv
import json
import os
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess as sp
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-compiler-performance'))
from workload import jobs, matrix, prepare, check_bytes
from cpu import symbols
from probes import link
from cost_build import REVISION

STAGES = ('frontend', 'basic', 'local', 'estimated')
DONE = b'standalone cost probe finished linked NIR\n'
COUNTS = ('materializations', 'routines_lowered', 'form_selection_passes',
          'plan_form_passes', 'plan_layout_solves', 'byte_encodings', 'sizing_walks',
          'procedure_tail_replays', 'procedure_binding_replays', 'regional_expansions',
          'regional_relinks', 'regional_blocks', 'procedure_binding_trials',
          'procedure_binding_invalidations', 'placement_verified_routines', 'rewrite_validation_checks',
          'late_cleanup_preservation_replays', 'callee_analysis_visits', 'budget_admissions',
          'rewrite_scans', 'rewrite_unchanged_scans', 'rewrite_proposals',
          'core_callee_scope_fallbacks', 'cost_conservative_tail')


def environment(stage, **extra):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith('ACTIONC_') and k != 'MallocNanoZone'}
    return dict(env, ACTIONC_COST=stage, **extra)


def folder(work, stage, case):
    return work / stage / 'O2' / case


def check_run(out, output, stage, diagnostics):
    check_bytes(diagnostics, out / 'diagnostics')
    if stage == 'frontend':
        if output.exists() or diagnostics != DONE:
            raise ValueError('frontend ran the backend or failed to reach optimized NIR')
    else:
        check_bytes(output.read_bytes(), out / 'xex')


def execute(build, out, args, stage, binary='actionc', **extra):
    path = out / 'probe.xex'
    path.unlink(missing_ok=True)
    env = environment(stage, **extra)
    cmd = [build / binary, *args, '-o', path]
    with (out / 'stdout').open('w+b') as out_log, (out / 'stderr').open('w+b') as err_log:
        start = time.perf_counter_ns()
        with sp.Popen(cmd, stdout=out_log, stderr=err_log, env=env) as child:
            _, status, usage = os.wait4(child.pid, 0)
            end = time.perf_counter_ns()
            child.returncode = os.waitstatus_to_exitcode(status)
        out_log.seek(0)
        err_log.seek(0)
        stdout, diagnostics = out_log.read(), err_log.read()
        if child.returncode:
            raise sp.CalledProcessError(child.returncode, cmd, stdout, diagnostics)
    check_run(out, path, stage, diagnostics)
    if binary == 'alloc':
        return {k: v for k, v in json.loads(stdout).items() if k != 'bins'}
    return dict(wall_s=(end-start)/1e9, cpu_s=round(usage.ru_utime+usage.ru_stime, 6),
                rss_kib=usage.ru_maxrss // 1024)


def timed(work):
    build = work / 'target/release'
    rows = []
    summary = []
    for case, _, args in jobs(work):
        times = {s: [] for s in STAGES}
        for reverse in (0, 1):
            for n in range(4):
                order = STAGES if (n + reverse) % 2 else STAGES[::-1]
                for stage in order:
                    usage = execute(build, folder(work, stage, case), args, stage)
                    if n:
                        rows.append(dict(case=case, stage=stage, reverse=reverse, round=n, **usage))
                        times[stage].append(usage)
            print(case, reverse, [round(median(r['wall_s'] for r in times[s]), 4)
                                  for s in STAGES], flush=True)
        for stage, records in times.items():
            summary.append(dict(case=case, stage=stage,
                                **{k: round(median(r[k] for r in records), 6) for k in records[0]}))
    matrix.write(HERE / 'samples.csv', rows)
    matrix.write(HERE / 'times.csv', summary)


def capture(work):
    build = work / 'target/release'
    with (HERE.parent / '6502-persistent-procedure-analysis/qualification.csv').open() as stream:
        known = {r['case']: r for r in csv.DictReader(stream)
                 if r['build'] == 'EFacts' and r['goal'] == 'O2'}
    prepare(work)
    if matrix.digest(work / 'inputs.csv') != matrix.digest(
            HERE.parent / '6502-incremental-callee-analysis/inputs.csv'):
        raise ValueError('input set changed')
    for case, _, args in jobs(work):
        for stage in STAGES:
            out = folder(work, stage, case)
            out.mkdir(parents=True, exist_ok=True)
            cmd = [build / 'actionc', *args, '--listing', out / 'listing', '-o', out / 'xex']
            for name in ('xex', 'listing', 'nir'):
                (out / name).unlink(missing_ok=True)
            result = sp.run(cmd, check=True, env=environment(stage, ACTIONC_COST_NIR=out / 'nir'),
                            capture_output=True)
            (out / 'diagnostics').write_bytes(result.stderr)
            check_bytes((out / 'nir').read_bytes(), folder(work, 'frontend', case) / 'nir')
            if stage == 'frontend':
                check_run(out, out / 'xex', stage, result.stderr)
            else:
                print(stage, case, (out / 'xex').stat().st_size, flush=True)
            if stage == 'estimated':
                for name in ('xex', 'diagnostics', 'listing'):
                    if matrix.digest(out / name) != known[case][name + '_sha256']:
                        raise ValueError(f'{name} differs from Estimated')


def accounting(stage, work):
    for key in ('materializations', 'plan_form_passes', 'form_selection_passes',
                'plan_layout_solves', 'byte_encodings'):
        if work.get(key) != 1:
            raise ValueError(f'{stage} expected one {key}')
    if work.get('sizing_walks') or any(v for k, v in work.items() if k.endswith('_fallbacks')):
        raise ValueError(f'{stage} unexpectedly retried')
    if work.get('cost_conservative_tail', 0) != int(stage == 'basic'):
        raise ValueError(f'{stage} used the wrong callee strategy')
    speculative = ('regional_relinks', 'regional_expansions', 'regional_blocks',
                   'procedure_binding_replays', 'procedure_tail_replays', 'rewrite_validation_checks',
                   'selection_schedules', 'budget_admissions', 'procedure_binding_trials',
                   'late_cleanup_preservation_replays', 'inline_trials', 'parameter_home_trials')
    if stage != 'estimated' and any(work.get(k) for k in speculative):
        raise ValueError(f'{stage} evaluated a proposal')
    if stage == 'estimated' and not work.get('regional_relinks'):
        raise ValueError('Estimated never linked a proposal')


def observed_work(build, args, out, stage):
    # Keep decision events for the whole program and detailed snapshots for one routine.
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        trace = Path(tmp) / 'trace'
        cmd = [build / 'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
               *args[2:], '--trace-mir6502', trace, '--trace-routine', 'r0',
               '--trace-max-bytes', str(512 << 20), '--emit-load']
        result = sp.run(cmd, check=True, env=environment(stage), capture_output=True)
        check_bytes(result.stdout, out / 'xex')
        manifest = json.loads((trace / 'manifest.json').read_text())
        if manifest['status'] != 'complete':
            raise ValueError(f'incomplete trace for {out}')
        counts = manifest['work']
        accounting(stage, counts)
        if stage == 'estimated':
            with (trace / 'events.jsonl').open() as events:
                outcome, = [e['data'] for e in map(json.loads, events)
                            if e['kind'] == 'cross-call-home-result']
            if (counts['procedure_binding_trials'] != 1 or not outcome['accepted']
                    or outcome['after_bytes'] != (out / 'xex').stat().st_size):
                raise ValueError(f'unexpected placement result for {out}')
            return counts, outcome['before_bytes']
        return counts, ''


def audit(work):
    build = work / 'target/release'
    link(build, build / 'deps', 'alloc')
    results = []
    for case, _, args in jobs(work):
        for stage in STAGES:
            out = folder(work, stage, case)
            stats = execute(build, out, args, stage, 'alloc')
            counts = {}
            before = ''
            size = 0
            digest = ''
            if stage != 'frontend':
                size = (out / 'xex').stat().st_size
                digest = matrix.digest(out / 'xex')
                counts, before = observed_work(build, args, out, stage)
            results.append(dict(case=case, stage=stage, xex=size, before_placement=before, **stats,
                                **{k: counts.get(k, 0) for k in COUNTS},
                                nir_sha256=matrix.digest(out / 'nir'), xex_sha256=digest))
            print(case, stage, size, stats['requests'], counts.get('regional_relinks', 0), flush=True)
    matrix.write(HERE / 'work.csv', results)


def moved_source(crate, work):
    # Reuse the standalone frame test verbatim. Give its compiler invocation
    # the same alternate origin as the captured diagnostic image.
    root = work / 'relocated'
    root.mkdir(exist_ok=True)
    source = crate / 'tests'
    shutil.copyfile(source / 'mr_robot.rs', root / 'mr_robot.rs')
    shutil.copytree(source / 'support', root / 'support', dirs_exist_ok=True)
    path = root / 'support/selection.rs'
    code = path.read_text()
    if code.count('with_origin(0x3000)') != 1:
        raise ValueError('unexpected full-game VM origin')
    path.write_text(code.replace('with_origin(0x3000)', 'with_origin(0x2800)'))
    return root / 'mr_robot.rs'


def vm(work, moved=False):
    build = work / 'target/release'
    crate = Path('tools/vm-runtime-tests')
    deps = crate / 'target/debug/deps'
    library = max(deps.glob('libactionc_vm-*.rlib'), key=lambda p: p.stat().st_mtime)
    for name, case, check in [('tn_dispatch', 'tn-standalone', 'directory_panels_and_copy'),
                              ('mr_robot', 'robot-full', 'full_frame')]:
        if moved and case != 'robot-full':
            continue
        tree = work / 'relocated' if moved else work
        source = moved_source(crate, work) if moved else crate / 'tests' / (name + '.rs')
        binary = tree / name
        cmd = ['rustc', '--edition=2024', '-O', '-L', f'dependency={build}/deps',
               '-L', f'dependency={deps}', '--extern', f'actionc={build}/libactionc.rlib',
               '--extern', f'actionc_vm={library}', '--test', source,
               '-o', binary]
        sp.run(cmd, check=True, env=dict(os.environ, CARGO_MANIFEST_DIR=str(crate.resolve())))
        for stage in STAGES[1:]:
            out = folder(tree, stage, case)
            if moved:
                out.mkdir(parents=True, exist_ok=True)
                args, = [a for c, _, a in jobs(work) if c == case]
                args[args.index('--origin') + 1] = '0x2800'
                sp.run([build / 'actionc', *args, '-o', out / 'xex'],
                       check=True, env=environment(stage))
            env = environment(stage, ACTIONC_SELECTION_IMAGE=out.resolve(), ACTIONC_TN_HOME_CYCLES='1')
            with (out / 'vm.log').open('w') as log:
                result = sp.run([binary, '--ignored', '--exact', 'standalone_selected_' + check,
                                 '--nocapture'], env=env, stdout=log, stderr=sp.STDOUT)
            print(stage, case, result.returncode, flush=True)
            observed = vm_result(out, case, stage, moved)
            if result.returncode != (0 if observed['status'] == 'pass' else 101):
                raise ValueError(f'unexpected VM status in {out}')


def vm_result(out, case, stage, moved):
    image = (out / 'xex').read_bytes()
    start, end = (int.from_bytes(image[i:i+2], 'little') for i in (2, 4))
    tn = case == 'tn-standalone'
    expected = 0x2c00 if tn else (0x2800 if moved else 0x3000)
    if image[:2] != b'\xff\xff' or start != expected or end < start:
        raise ValueError(f'invalid first segment in {out}')
    log = (out / 'vm.log').read_text()
    row = dict(case=case, stage=stage, origin=f'${start:04X}', end=f'${end:04X}',
               xex=len(image), status='pass', init_panels='', play='', draw='',
               xex_sha256=matrix.digest(out / 'xex'))
    if not tn and not moved and stage in ('basic', 'local'):
        # Keep the actual failure at the normal origin in the results.
        error = ('UnsupportedOpcode { pc: 39753, opcode: 12 }' if stage == 'basic'
                 else 'did not reach $9084')
        if end < 0x9800 or error not in log or 'FAILED. 0 passed; 1 failed' not in log:
            raise ValueError(f'changed full-game failure in {out}')
        row['status'] = 'fail'
    else:
        if 'test result: ok. 1 passed; 0 failed' not in log or (not tn and end >= 0x9800):
            raise ValueError(f'expected a passing standalone VM check in {out}')
        if tn:
            row['init_panels'], = re.findall(r'TN InitPanels 64 files (\d+) cycles', log)
        else:
            (row['play'], row['draw']), = re.findall(
                r'full play=(\d+) draw=(\d+) state=\[4, 109, 10, 4\]', log)
    return row


def sample(work):
    binary = work / 'target/release/actionc'
    with (HERE / 'times.csv').open() as stream:
        medians = {(r['case'], r['stage']): float(r['wall_s']) for r in csv.DictReader(stream)}
    for case, _, args in jobs(work):
        for stage in STAGES:
            out = folder(work, stage, case)
            path = out / 'sample.xex'
            path.unlink(missing_ok=True)
            repeats = 1 + int(4 / medians[case, stage])
            env = environment(stage, ACTIONC_COST_REPEATS=str(repeats))
            with (out / 'sample.log').open('wb') as log:
                with sp.Popen([binary, *args, '-o', path], env=env, stderr=log) as child:
                    sp.run(['sample', str(child.pid), '60', '1', '-file', out / 'sample.txt'],
                           check=True, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
                    if child.wait():
                        raise ValueError(f'could not profile {case} {stage}')
            if (out / 'sample.log').read_bytes() != (out / 'diagnostics').read_bytes() * repeats:
                raise ValueError(f'changed profile diagnostics {case} {stage}')
            check_run(out, path, stage, (out / 'diagnostics').read_bytes())
            print(case, stage, repeats, flush=True)


def reference(work, base):
    """Check that the diagnostic hooks have not distorted the full search."""
    previous = HERE.parent / '6502-persistent-procedure-analysis'
    with (previous / 'builds.csv').open() as stream:
        old, = [r for r in csv.DictReader(stream) if r['build'] == 'EFacts']
    if old['actionc'] != matrix.digest(base / 'actionc'):
        raise ValueError('expected the prior EFacts executable')
    trials = []
    for case, _, args in jobs(work):
        out = folder(work, 'estimated', case)
        for n in range(5):
            pair = [('study', work / 'target/release'), ('previous', base)]
            for label, build in pair if n % 2 else pair[::-1]:
                usage = execute(build, out, args, 'estimated', ACTIONC_PERSISTENCE_RUN='facts')
                if n:
                    trials.append(dict(case=case, build=label, round=n, **usage))
        print(case, [median(r['wall_s'] for r in trials if r['build'] == k and r['case'] == case)
                     for k, _ in pair], flush=True)
    matrix.write(HERE / 'reference.csv', trials)


# Each sample belongs to one scope. Keep the work caused by a placement
# decision together, even when it calls the same functions as the first pass.
MIR = 'actionc::mir6502::'
SCOPES = {
    'linked_nir': 'actionc::compiler::linked::prepare',
    'placement_resume': MIR + 'preparation::finish_resume',
    'placement_rebind': MIR + 'materialize::rebind_procedures',
    'placement_other': MIR + 'parameter_homes::select_output',
    'core': MIR + 'materialize::materialize_core',
    'late': MIR + 'finish_materialization',
    'cleanup': MIR + 'finish_emission_preparation',
    'other_materialization': MIR + 'materialize_program_with_origin_and_runtime_preserving',
    'other_backend': MIR + 'generate_output_impl',
}


def classify(text, names):
    graph = text.split(': actionc\n', 1)[1].split('Total number in stack')[0]
    # sample also prints bare addresses for unresolved stack frames.
    frames = re.findall(r'^([ +!|:]*)(\d+) (\S+)(?:  \(in ([^)]+)\)|$)', graph, re.M)
    # Inherit the highest priority enclosing scope. In particular any
    # later passes under finish_resume belong to placement_resume.
    priority = {name: n for n, name in enumerate(SCOPES.values())}
    other = len(priority)
    stack, counts = [], Counter()
    for prefix, samples, symbol, lib in frames:
        depth = (len(prefix) - 6) // 2
        if not 0 <= depth <= len(stack):
            raise ValueError('incomplete sample stack')
        del stack[depth:]
        scope = stack[-1] if stack else None
        if scope is not None:
            counts[scope] -= int(samples)
        frame = names.get(symbol, symbol) if lib == 'actionc' else ''
        if frame == 'actionc::cli::run_compiler':
            scope = other
        if scope is not None:
            scope = min(scope, priority.get(frame, other))
            counts[scope] += int(samples)
        stack.append(scope)
    if not counts.total() or min(counts.values()) < 0:
        raise ValueError('missing or inconsistent compiler worker')
    return dict(samples=counts.total(),
                **{k: counts[i] for i, k in enumerate((*SCOPES, 'other'))})


def profiles(work):
    names = symbols(work / 'target/release/actionc')
    rows = []
    for case, _, _ in jobs(work):
        for stage in STAGES:
            path = folder(work, stage, case) / 'sample.txt'
            counts = classify(path.read_text(), names)
            full = stage == 'estimated'
            if (bool(counts['placement_resume']) != full or bool(counts['placement_rebind']) != full
                    or bool(counts['core']) != (stage != 'frontend')):
                raise ValueError(f'unexpected profile for {case} {stage}')
            rows.append(dict(case=case, stage=stage, **counts))
    matrix.write(HERE / 'profiles.csv', rows)


def report(work):
    profiles(work)
    rows = []
    for case, _, _ in jobs(work):
        trees = [work, work / 'relocated'] if case == 'robot-full' else [work]
        for tree in trees:
            for stage in STAGES[1:]:
                rows.append(vm_result(folder(tree, stage, case), case, stage, tree != work))
    matrix.write(HERE / 'vm.csv', rows)
    build = work / 'target/release'
    host = sp.check_output(['sysctl', '-n', 'machdep.cpu.brand_string'], text=True).strip()
    matrix.write(HERE / 'build.csv', [dict(
        revision=REVISION, host=host,
        rustc=sp.check_output(['rustc', '-V'], text=True).strip(),
        inputs_sha256=matrix.digest(work / 'inputs.csv'),
        actionc=matrix.digest(build / 'actionc'), emit=matrix.digest(build / 'actionc-emit'))])


if __name__ == '__main__':
    commands = dict(capture=capture, audit=audit, vm=vm, relocated=lambda w: vm(w, True),
                    timed=timed, sample=sample, report=report, reference=reference)
    commands[sys.argv[1]](*map(Path, sys.argv[2:]))
