"""Private, untimed differential checks in a disposable compiler tree."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import tempfile

import matrix


def patch(path, before, after):
    text = path.read_text()
    assert before in text, before
    path.write_text(text.replace(before, after))


def instrument(src):
    # Enable the existing recomputation assertions in this copy only. Collect
    # time even with the event budget at zero. No timer runs in timed builds.
    m = src / 'mir6502'
    prefix = m / 'materialize/prefix.rs'
    patch(prefix, '    #[cfg(test)]\n    pub check_hits:', '    pub check_hits:')
    patch(prefix, '                #[cfg(test)]\n                if self.check_hits', '            if self.check_hits')
    patch(prefix, '            runtime: Some(runtime),', '            check_hits: true,\n            runtime: Some(runtime),')
    patch(m / 'materialize/stats.rs', '    #[cfg(test)]\n    pub(super) fn same_records',
          '    pub(super) fn same_records')
    # One counting binary can exercise both independent axes. This branch is
    # absent in the four normal release binaries used for timings and listings.
    for path in [m / 'mod.rs', m / 'byte_products.rs', m / 'materialize/direct_aggregate.rs']:
        patch(path, 'selection::BOUNDED', 'selection::profile_bounded()')
    patch(m / 'mod.rs', 'selection::REUSE', 'selection::profile_reuse()')
    patch(m / 'mod.rs', '    row_address::inventory(&selected.program, trace);',
          '''    eprintln!("@product {} {}", trace::identity(&format!("{:?}", selected.program)),
              trace::identity(&format!("{:?}", selected.output)));
    row_address::inventory(&selected.program, trace);''')
    patch(m / 'mod.rs', '    if let Some(selected_core) = selected_core {',
          '''    eprintln!("@prepared {} {}", trace::identity(&format!("{:?}", baseline.program)),
        trace::identity(&format!("{:?}", baseline.checkpoint().map(|c|c.input.clone()))));
    if let Some(selected_core) = selected_core {''')
    patch(m / 'trace.rs', '        let session = self.session.as_ref()?;\n        if !self.enabled() {',
          '''        if matches!(kind, "selection" | "inline-selection" | "helper-placement" |
             "direct-aggregate-result" | "goal-comparison" | "selection-refinement") {
            eprintln!("@decision {kind} {}", data());
            return None;
        }
        let session = self.session.as_ref()?;
        if !self.enabled() {''')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('observer', type=Path)
    parser.add_argument('--threads', type=int, default=3)
    parser.add_argument('--builds', default='ABCD')
    parser.add_argument('--cases', nargs='+')
    parser.add_argument('--quiet', action='store_true')
    parser.add_argument('--reference', help='Require all products to match this control')
    parser.add_argument('--output', type=Path)
    options = parser.parse_args()
    work = options.work
    for goal in matrix.GOALS:
        for build in options.builds:
            (work / build / goal).mkdir(exist_ok=True, parents=True)

    def observe(job):
        case, goal, args = job
        for flag in ['--listing', '-o']:
            index = args.index(flag)
            del args[index:index+2]
        rows = []
        for build in options.builds:
            with tempfile.TemporaryDirectory(dir=work) as temporary:
                trace = Path(temporary) / 'events'
                command = [options.observer, '--profile', 'modern', '--backend', 'mir6502', *args[2:],
                           '--trace-mir6502', trace, '--trace-max-bytes', '0', '--emit-load']
                result = subprocess.run(command, env=dict(os.environ, WORK_POLICY=build,
                                        ACTIONC_MIR6502_PEEPHOLES='off' if options.quiet else 'sites'), capture_output=True)
                if result.returncode:
                    raise RuntimeError((case, goal, build, result.stderr[-2048:]))
                expected = work / (options.reference or build) / goal / (case + '.xex')
                assert result.stdout == expected.read_bytes(), (case, goal, build)
                stats = json.loads((trace / 'manifest.json').read_text())['work']
                assert sum(v for k, v in stats.items() if k.startswith('core_entry_')) == stats['materializations']
                if build in 'CD':
                    assert stats.get('core_entry_baseline', 0) == stats['selection_schedules']
                    assert stats.get('core_entry_family', 0) <= stats.get('selection_batches', 0)
                    assert stats.get('core_entry_inline', 0) <= stats.get('inline_trials', 0)
                    assert not stats.get('inline_replay_materializations', 0)
                records = result.stderr.splitlines()
                decisions = [r for r in records if r.startswith(b'@decision')]
                artifact = [r for r in records if r.startswith((b'@product', b'@prepared'))]
                reports = [r for r in records if not r.startswith(b'@')]
                assert artifact, (case, goal, build)
                hashes = [sha256(b'\n'.join(group)).hexdigest() for group in [decisions, artifact, reports]]
                rows.append(dict(case=case, goal=goal, build=build, decisions=hashes[0],
                                 product=hashes[1], reports=hashes[2], **stats))
                (work / build / goal / (case + '.decisions')).write_bytes(b'\n'.join(decisions))
        return rows

    selected = [j for j in matrix.jobs(work) if not options.cases or j[0] in options.cases]
    with ThreadPoolExecutor(options.threads) as pool, (options.output or work / 'profiles.jsonl').open('w') as stream:
        futures = [pool.submit(observe, job) for job in selected]
        import concurrent.futures
        for future in concurrent.futures.as_completed(futures):
            for row in future.result():
                print(json.dumps(row), file=stream, flush=True)


if __name__ == '__main__':
    main()
