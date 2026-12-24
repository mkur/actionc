"""Instrument a disposable source copy and build the read-only survey CLI."""
from pathlib import Path
import shutil
import subprocess
import sys

out = Path(sys.argv[1]).resolve()
tree = out / 'tree'
tree.mkdir(parents=True)
# Use the actual working compiler, including local changes and new modules.
for path in ('Cargo.toml', 'Cargo.lock', 'build.rs'):
    shutil.copy(path, tree)
for path in ('src', 'build_support', 'crates', 'embedded', 'corpora', 'atr', 'roms'):
    shutil.copytree(path, tree/path, ignore=shutil.ignore_patterns('target', '.git'))
module = tree / 'src/mir6502/mod.rs'
body = module.read_text()
call = '    materialize_program_with_origin_and_runtime_traced(program, config, origin, runtime, &crate::mir6502::trace::Trace::disabled())'
assert body.count(call) == 1
module.write_text(body.replace(call, call + '.inspect(|p| materialize::peepholes::audit_word_results(p, origin))'))
file = tree / 'src/mir6502/materialize/peepholes.rs'
body = file.read_text()
i = body.index('    let mut plans =', body.index('fn discover_staged_word_forwards('))
file.write_text(body[:i] + '    audit_results_at(None, routine, context, layout);\n' +
                body[i:] + '\n' + Path(__file__).with_suffix('.rs').read_text())
subprocess.run(['cargo', 'build', '--locked', '--release', '--bin', 'actionc-emit',
                '--target-dir', tree/'target'], cwd=tree, check=True)
