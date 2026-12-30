"""Measure heap released by the final owner of each frozen summary, outside timing."""
from collections import Counter
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

from study import HERE, measure

REVISION = '97c5cdbb'


def insert(path, key, text):
    source = path.read_text()
    if source.count(key) != 1:
        raise ValueError(f'expected one {key!r} in {path}')
    path.write_text(source.replace(key, text + key))


def instrument(root):
    # Only the temporary worktree is instrumented. Use the same allocation
    # accounting as the independent CLI probe, with a single test thread.
    allocator = root / 'docs/benchmarks/6502-compiler-performance/alloc.rs'
    code = allocator.read_text().split('fn main()')[0]
    with (root / 'src/lib.rs').open('a') as library:
        library.write('\nmod payload {\n' + code + '''
            pub fn live() -> usize { COUNTS.live.load(Relaxed) }
        }
        ''')
    mir = root / 'src/mir6502'
    bundles = mir / 'late_cleanup/preservation/summaries.rs'
    insert(bundles, 'impl Bundle {', '''
impl Drop for Bundle {
    fn drop(&mut self) {
        if Arc::strong_count(&self.facts) == 1 {
            let key = Arc::as_ptr(&self.facts);
            let empty = Arc::new(Facts::default());
            let before = crate::payload::live();
            drop(std::mem::replace(&mut self.facts, empty));
            let bytes = before - crate::payload::live();
            eprintln!("released {key:p} {bytes}");
        }
    }
}
''')
    insert(bundles, 'trace.count("persistent_rewrite_hits"', '''
            eprintln!("hit {:?} {:p}", d.family, Arc::as_ptr(&item.facts));
            ''')
    insert(bundles, '        }\n        valid\n', '''
            eprintln!("held {:?} {:p}", d.family, Arc::as_ptr(&pending.last().unwrap().facts));
''')
    with (mir / 'selection/fixed/workload.rs').open('a') as workload:
        workload.write('''
#[test]
fn standalone_summary_payload() {
    workloads(|input, config, origin, policy| {
        eprintln!("payload {policy:?} {origin:#06x}");
        let mut t = Trace::disabled();
        t.policy = policy;
        t.planned = true;
        t.transaction = Some(Default::default());
        mir::generate_request(input, origin, config, Runtime::Standalone, &t).unwrap()
    });
}
''')


def reconcile(lines):
    live, entries, counts = {}, [], Counter()
    for line in lines:
        if line.startswith(('held ', 'hit ')):
            event, family, key = line.split()
            if event == 'held':
                if key in live:
                    raise ValueError('reused a live allocation')
                live[key] = len(entries)
                entries.append([1, 0])
            elif key not in live:
                raise ValueError('borrowed a retired bundle')
            counts[family, event] += 1
        elif line.startswith('released '):
            _, key, size = line.split()
            entries[live.pop(key)][1] = int(size)
            entries.append([-1, -int(size)])
    if live or not entries:
        raise ValueError('missing final release')
    n = peak = size = peak_bytes = 0
    for change, delta in entries:
        n += change
        size += delta
        peak = max(peak, n)
        peak_bytes = max(peak_bytes, size)
    return counts, peak, peak_bytes


def collect(work, captures):
    work = work.resolve()
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        path = Path(tmp) / 'source'
        sp.run(['git', 'worktree', 'add', '-q', '--detach', path, REVISION], check=True)
        try:
            (path / 'build').symlink_to(Path('build').resolve(), target_is_directory=True)
            instrument(path)
            env = dict(os.environ, ACTIONC_MIR6502_PERSISTENCE='facts',
                       ACTIONC_PROCEDURE_CAPTURES=str(captures.resolve()))
            cmd = ['cargo', 'test', '--release', '--locked', '--lib', '--target-dir',
                   work / 'payload-target', 'standalone_summary_payload', '--',
                   '--nocapture', '--test-threads=1']
            with (work / 'payload.log').open('w') as log:
                sp.run(cmd, check=True, cwd=path, env=env, stderr=log)
        finally:
            sp.run(['git', 'worktree', 'remove', '--force', path], check=True)
    records = []
    for group in (work / 'payload.log').read_text().split('\npayload ')[1:]:
        header, *lines = group.splitlines()
        policy, origin = header.split()
        label = policy[0] + 'Facts'
        case = {'0x2c00': 'tn-standalone', '0x3000': 'robot-full'}[origin]
        counts, peak, size = reconcile(lines)
        from compare import manifest
        reference = manifest(work / label / 'O2' / case)['work']
        if (sum(counts.values()) != reference['persistent_rewrite_requests']
                or sum(n for (_, k), n in counts.items() if k == 'hit') != reference['persistent_rewrite_hits']):
            raise ValueError(f'replay counts disagree for {label} {case}')
        for family in sorted({family for family, _ in counts}):
            records.append(dict(build=label, case=case, goal='O2', family=family,
                                builds=counts[family, 'held'], hits=counts[family, 'hit'],
                                request_peak_bundles=peak, request_peak_bytes=size))
    if len({(r['build'], r['case']) for r in records}) != 4:
        raise ValueError('incomplete controls')
    measure.save(HERE / 'retention.csv', records)


if __name__ == '__main__':
    collect(*map(Path, sys.argv[1:]))
