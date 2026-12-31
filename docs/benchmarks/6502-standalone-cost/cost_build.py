"""Generate one isolated standalone study build. Never edit the checked-out compiler."""
from pathlib import Path
import os
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
REVISION = 'f754d871c3e725a10b6c03459755c976260bf99e'


def patch(root, name, before, after):
    path = root / 'src' / (name + '.rs')
    raw = path.read_bytes().decode()

    def change(text):
        text = text.replace('\r\n', '\n')
        if text.count(before) != 1:
            raise ValueError(f'expected one match in {name}: {before}')
        return text.replace(before, after)

    result = change(raw)
    if change(raw.replace('\r\n', '\n').replace('\n', '\r\n')) != result:
        raise ValueError(f'line endings changed the patch in {name}')
    path.write_text(result)


def instrument(root):
    shutil.copyfile(HERE / 'cost.rs', root / 'src/cost.rs')
    patch(root, 'lib', 'mod action_abi;', 'mod cost;\nmod action_abi;')
    # Stop on the actual compile path after linked NIR refinement. Let the
    # Result unwind all frontend ownership before the CLI returns success.
    key = '    let config = mir6502_config(\n        request.profile,'
    patch(root, 'compiler/mod', key, '''    if crate::cost::nir(&nir) { return Err(CompileError::configuration(crate::cost::DONE)); }
''' + key)
    key = 'let compiled = match compile_file_with_request(Path::new(&input_path), &request) {\n            Ok(compiled) => compiled,'
    patch(root, 'cli', key, key + '''
            Err(error) if crate::cost::completed(&error) => return,''')
    key = '.spawn(move || run_compiler(flavor, args))'
    patch(root, 'cli', key, '''.spawn(move || {
            // Only sampling repeats within one process.
            if let Ok(repeats) = std::env::var("ACTIONC_COST_REPEATS") {
                for _ in 1..repeats.parse::<usize>().unwrap() {
                    run_compiler(flavor, args.clone());
                }
            }
            run_compiler(flavor, args)
        })''')
    key = '    mir6502::Mir6502Config {\n        initial_error_handler_exits,'
    patch(root, 'compiler/mod', key, '    crate::cost::settings(' + key.lstrip())
    key = '    }\n}\n\n#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub(crate) enum Backend'
    patch(root, 'compiler/mod', key, '    })' + key[5:])

    # The peephole master switch also guards required conversion of
    # virtual Boolean branches to flag tests. Keep only that conversion.
    patch(root, 'mir6502/materialize/temps', 'if !config.enable_peepholes {',
          'if !config.enable_peepholes && !crate::cost::single() {')
    # Basic does not use speculative callee contracts. Take the normal
    # conservative tail immediately instead of running a failed first pass.
    key = '    run_with(program, stats, homes, trace, mode, |p, s, h, facts, t| {'
    patch(root, 'mir6502/materialize/callee_scope', key, '''    if crate::cost::basic() {
        trace.count("cost_conservative_tail", 1);
        let ok = super::finish_core_callee_tail(program, config, origin, stats, homes, None, trace)?;
        assert!(ok, "conservative tail must complete");
        return Ok(());
    }
''' + key)

    # Same interface resolution and checked materialization as the compiler.
    # Take the single-input evaluator without the trial driver or its caches.
    patch(root, 'mir6502/selection', '\nfn evaluate(\n', '\npub(super) fn evaluate(\n')
    key = '    trace.count("selection_schedules", 1);'
    patch(root, 'mir6502/mod', key, '''    if crate::cost::single() {
        let mut trial = materialize::prefix::Trial::new(runtime, None, false);
        let prepared = selection::evaluate(&mut trial, program, &materialize_config,
            origin, runtime, false, &trace.for_core("core_entry_baseline"))?;
        return Ok(LateProgram::new(prepared.into_program(), origin));
    }
''' + key)
    key = '        .filter(|_| owner.policy.procedures())'
    patch(root, 'mir6502/materialize/procedure', key, key + '\n        .filter(|_| !crate::cost::single())')
    key = ' && let Some(checkpoint) = checkpoint\n'
    patch(root, 'mir6502/materialize', key, ' && !crate::cost::single()' + key)
    key = '    let selected = materialize::direct_aggregate::select('
    patch(root, 'mir6502/mod', key, '''    if crate::cost::single() {
        let input = lower_program(nir)?;
        trace.bind_routines(&input);
        trace.snapshot("lowered", &input);
        let prepared = materialize_program_with_origin_and_runtime_preserving(
            input, config, origin, runtime, trace,
            &mut late_cleanup::preservation::Preservation::new(false), None)?;
        let image = finalize_image(nir, prepared.into_program(), origin, runtime,
            trace, FinalImage::Prepared)?.encode(trace, "final-artifact")?;
        trace.select_final_artifact(image.trace_snapshot);
        return Ok(image.output);
    }
''' + key)


def build(work):
    work = work.resolve()
    root = work / 'source'
    work.mkdir(parents=True, exist_ok=True)
    sp.run(['git', 'worktree', 'add', '-q', '--detach', root, REVISION], check=True)
    try:
        instrument(root)
        env = {k: v for k, v in os.environ.items() if not k.startswith('ACTIONC_')}
        env['ACTIONC_MIR6502_SELECTION'] = 'estimated'
        sp.run(['cargo', 'build', '--locked', '--release', '--lib', '--bin', 'actionc',
                '--bin', 'actionc-emit', '--target-dir', work / 'target'], cwd=root, env=env, check=True)
    finally:
        sp.run(['git', 'worktree', 'remove', '--force', root], check=True)


if __name__ == '__main__':
    build(Path(sys.argv[1]))
