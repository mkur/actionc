"""Install two independent experiments in fresh directories outside the source root."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / '6502-post-layout'))
from instrument import edit, scratch


def products(dest):
    path = scratch(dest) / 'mir6502/materialize/runtime/products.rs'
    edit(path, '    preceding: &[MirOp],', '    peer: &MirValue,\n    preceding: &[MirOp],')
    edit(path, '    let mut second = None;', '''    let preceding = match preceding {
        [rest @ .., MirOp::Load { dst, width: MirWidth::Byte, .. }]
           if matches!(peer, MirValue::Def(def) if def == dst) => rest,
        _ => preceding,
    };
    let mut second = None;''')
    edit(path, 'MirOp::Extend { signed: false, .. },',
         'MirOp::Extend { signed: false, .. } | MirOp::Load { width: MirWidth::Byte, .. },')
    s = path.read_text()
    for x, y in [('left', 'right'), ('right', 'left')]:
        assert s.count(f'operand({x}, before,') == 2
        s = s.replace(f'operand({x}, before,', f'operand({x}, {y}, before,')
    path.write_text(s)


def helper(dest):
    path = scratch(dest) / 'mir6502/runtime.rs'
    s = path.read_text()
    start = s.index('const GENERATED_BYTE_MULTIPLY_BYTES: [u8; 42]')
    end = s.index('];', start) + 2
    # Keep the original scratch exit values and let the existing emitter append RTS.
    path.write_text(s[:start] + '''const GENERATED_BYTE_MULTIPLY_BYTES: [u8; 31] = [
  0x85,0x83,0x86,0x86,0xA9,0x00,0x85,0x82,0x85,0x84,0xA0,0x08,0x46,0x86,
  0x90,0x03,0x18,0x65,0x83,0x6A,0x66,0x86,0x88,0xD0,0xF5,
  0x85,0x87,0xA5,0x86,0xA6,0x87,
];''' + s[end:])


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Run without -O')
    out = Path(sys.argv[1])
    products(out / 'probe')
    helper(out / 'helper-probe')
