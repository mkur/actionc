"""Measure the two flag queries again using the effect summary already in apply_op."""
from pathlib import Path
import sys
from experiments import install
from instrument import edit


def generate(dest):
    install(dest)
    path = dest / 'src/mir6502/analysis/machine_values.rs'
    for name in ('explicit_zn_register_result', 'explicit_zn_result'):
        start = 'fn ' + name + '(\n'
        edit(path, start, start + '    flags: crate::mir6502::analysis::effects::MirFlagSet,\n')
        edit(path, name + '(op, ', name + '(effects.machine.flag_writes, op, ')
    flags = '    let flags = classify_op(op).machine.flag_writes;\n'
    text = path.read_text()
    if text.count(flags) != 2:
        raise ValueError('flag query sites changed')
    path.write_text(text.replace(flags, ''))


if __name__ == '__main__':
    generate(Path(sys.argv[1]).resolve())
