"""Generate a private libtest executable. No compiler hooks outside the copy."""
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import json

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent / '6502-standalone-cost'))
from cost_build import patch


def allocator():
    source = (HERE.parent / '6502-compiler-performance/alloc.rs').read_bytes().decode()

    def convert(raw):
        lib, sep, _ = raw.replace('\r\n', '\n').partition('fn main() {')
        if not sep or lib.count('sampling::sample(n);') != 1:
            raise ValueError('unexpected allocator')
        return lib.replace('        #[cfg(sample_requests)]\n        sampling::sample(n);', '')

    result = convert(source)
    if convert(source.replace('\r\n', '\n').replace('\n', '\r\n')) != result:
        raise ValueError('allocator depends on line endings')
    return result + """
pub const ENABLED: bool = true;
static BASE: AtomicUsize = AtomicUsize::new(0);
pub fn reset(){
    for bin in &COUNTS.bins {bin.store(0,Relaxed);}
    let live=COUNTS.live.load(Relaxed);
    BASE.store(live,Relaxed);
    COUNTS.peak.store(live,Relaxed);
}
pub fn read()->[usize;2] {
    [COUNTS.bins.iter().map(|bin|bin.load(Relaxed)).sum(),
     COUNTS.peak.load(Relaxed)-BASE.load(Relaxed)]
}
"""


def instrument(root, alloc):
    early = 'mir6502/selection/early'
    directory = root / 'src' / early
    shutil.copyfile(HERE / 'measure.rs', directory / 'measure.rs')
    (directory / 'measure').mkdir()
    (directory / 'measure/allocator.rs').write_text(allocator() if alloc else """
pub const ENABLED: bool = false;
pub fn reset(){}
pub fn read()->[usize;2]{[0;2]}
""")
    patch(root, early, 'mod audit;', 'mod audit;\npub(in crate::mir6502) mod measure;')
    patch(root, 'mir6502/mod', 'generate_request(nir, origin, config, runtime, &trace.output_request(runtime))',
          'selection::early::measure::request(nir, origin, config, runtime, trace)')
    patch(root, early, '    early: bool,', '    pub measured: bool,\n    early: bool,')
    patch(root, early, '        self.core_plan = core', '        measure::start();\n        self.core_plan = core')
    leaf = 'mir6502/preparation/leaf'
    patch(root, leaf, 'run.bound_core = Some(core.clone())',
          'if !run.measured { run.bound_core = Some(core.clone()) }')
    patch(root, leaf, '    };\n    tx.plans.replace(reference);\n    trial\n}',
          '    };\n    tx.plans.replace(reference);\n    super::super::selection::early::measure::stop();\n    trial\n}')
    # All measured arms retain one copy of the actual placed candidate for
    # the independent post-request checker. Never clone the ordinary image.
    patch(root, early, '        let id = self.trials.len();',
          '        if self.measured { return Some(0); }\n        let id = self.trials.len();')
    patch(root, early, '        assert!(self.trials[id].winner.replace(image.clone()).is_none());',
          '''        if self.measured {
            assert!(self.candidate.replace(image.clone()).is_none());
        } else { assert!(self.trials[id].winner.replace(image.clone()).is_none()); }''')
    patch(root, early, '        self.final_program = Some(image.program.clone());',
          '        if !self.measured { self.final_program = Some(image.program.clone()); }')


def build(root, alloc):
    root.mkdir(parents=True)
    for path in ROOT.iterdir():
        if path.name in ('Cargo.toml', 'Cargo.lock'):
            shutil.copyfile(path, root / path.name)
        elif path.name not in ('.git', 'target', 'src'):
            (root / path.name).symlink_to(path)
    shutil.copytree(ROOT / 'src', root / 'src')
    instrument(root, alloc)
    env = {k: v for k, v in os.environ.items() if not k.startswith('ACTIONC_')}
    env['ACTIONC_MIR6502_SELECTION'] = 'estimated'
    result = sp.run(['cargo', 'test', '--locked', '--release', '--lib', '--no-run',
                     '--message-format=json-render-diagnostics'], cwd=root, env=env,
                    stdout=sp.PIPE, check=True, text=True)
    binary, = [r['executable'] for r in map(json.loads, result.stdout.splitlines())
               if r.get('executable')]
    (root / 'probe').symlink_to(binary)


if __name__ == '__main__':
    dest = Path(sys.argv[1]).resolve()
    build(dest, '--alloc' in sys.argv)
