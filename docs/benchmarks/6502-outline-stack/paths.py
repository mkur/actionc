"""Probe the stack at the eight disputed sites in each linked TN variant."""
import argparse
import re
from pathlib import Path
from py65.devices.mpu6502 import MPU
from py65.disassembler import Disassembler


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--production', nargs=2, type=Path, metavar=('BASE', 'SELECTED'),
                    help='Compare two ordinary size builds without the unrestricted probe')
args = parser.parse_args()
if args.production:
    directories = dict(zip(('base', 'both'), args.production))
else:
    directories = {m: Path(m) for m in ['base', 'both', 'ceiling']}


def load(case, mode):
    path = directories[mode] / case
    source = path.with_suffix('.asm').read_text()
    labels = {n: int(a, 16) for n, a in re.findall(r'^; ===== PROC (\S+) \$([0-9A-F]{4})', source, re.M)}
    for name in ['active', 'v']:
        labels[name] = int(source.split(f'global_{name}:\n')[1].split('; $')[1][:4], 16)
    image = path.with_suffix('.xex').read_bytes()
    assert image[:4] == b'\xff\xff\x00\x2c'
    end = int.from_bytes(image[4:6], 'little') + 1
    assert len(image) == end - 0x2c00 + 12
    ram = bytearray(65536)
    ram[0x2c00:end] = image[6:-6]
    for name in ['Window', 'Print', 'UpdDis']:
        ram[labels[name]] = 0x60  # stub UI only
    ram[labels['v']:labels['v']+2] = (0x70ff).to_bytes(2, 'little')
    for i in range(256):
        ram[0x70ff+2*i:0x7101+2*i] = (0x8000 + 18*i).to_bytes(2, 'little')
        ram[0x8000+18*i] = 0x7f if i & 1 else 0
        ram[0x8001+18*i] = i
    ram[0x100:0x200] = bytes([0xcd])*256
    return ram, labels


def check_witnesses(image, mode):
    """Walk the six linked setups up to their original direct calls."""
    ram, loc = image
    cpu = MPU(memory=ram)
    dis = Disassembler(cpu)
    helper = loc['ACTIONC.OUTLINE.Scale2']
    v = loc['v']
    inline = (b'\x0a\xa8\xad' + v.to_bytes(2, 'little') + b'\x85\xac\xad'
              + (v+1).to_bytes(2, 'little') + b'\x69\x00\x85\xad')
    assert ram[helper:helper+15] == inline + b'\x60'
    setup = inline if mode == 'base' else b'\x20' + helper.to_bytes(2, 'little')
    ordinary = {'ASL', 'TAY', 'LDA', 'STA', 'ADC', 'INY', 'TAX', 'DEY', 'LDY', 'LDX', 'CLC'}
    for owner, target, n in [('Sort', 'Fnamecmp', 2), ('TagAll', 'Store', 1),
                             ('View', 'Convert', 1), ('Delete', 'Convert', 1),
                             ('Rename', 'Convert', 1)]:
        start = loc[owner]
        end = ram.index(b'\x20' + loc[target].to_bytes(2, 'little'), start)
        assert ram[start:end].count(setup) == n
        pc = ram.index(setup, start, end)
        while pc < end:
            width, inst = dis.instruction_at(pc)
            op = inst.split()[0]
            assert op in ordinary or (op == 'JSR' and cpu.WordAt(pc+1) == helper)
            pc += width
        assert pc == end


def run(image, mode, name, n, sp):
    ram, loc = image
    mem = ram.copy()
    cpu = MPU(memory=mem, pc=0x600)
    cpu.sp = sp
    # The four observable command entries are reached through the linked table.
    command = {'View': 1, 'Delete': 3, 'Rename': 4, 'TagAll': 5}.get(name)
    cpu.a = command or n
    entry = loc['MakeJmp' if command else name]
    mem[0x600:0x603] = bytes([0x20, entry & 255, entry >> 8])
    active = loc['active']
    mem[active] = n if name == 'TagAll' else 2
    mem[active+4] = n
    entered = hits = peak = 0
    stop = loc['Convert'] if name in ['View', 'Delete', 'Rename'] else (
        loc['Fnamecmp'] if name == 'Sort' else 0x603)
    for _ in range(10000):
        peak = max(peak, (sp-cpu.sp) & 255)
        if cpu.pc == stop:
            break
        entered += cpu.pc == loc[name]
        hits += cpu.pc == loc['ACTIONC.OUTLINE.Scale2']
        cpu.step()
    else:
        raise AssertionError((name, n, hex(cpu.pc)))
    assert entered == 1
    if name == 'Sort':
        assert (cpu.a, cpu.x, cpu.y, mem[0xa3]) == (0, 0x80, 18, 0x80)
        expected = 2
    elif name == 'TagAll':
        assert all(mem[0x8000 + 18*i] == 0x7f for i in range(n))
        assert mem[active+8] == n
        expected = n
    elif name in ['IsTagged', 'RowMarker']:
        assert cpu.a == mem[0xa0] == (n if name == 'RowMarker' else (0x7f if n & 1 else 0))
        expected = int(mode == 'ceiling')
    else:
        assert cpu.a + 256*cpu.x == 0x8000 + 18*n
        expected = 1
    assert hits == (0 if mode == 'base' else expected)
    assert (sp-cpu.sp) & 255 == (0 if stop == 0x603 else 4)
    if name in ['IsTagged', 'RowMarker']:
        assert peak == (4 if mode == 'ceiling' else 2)
    else:
        assert peak == (2 if name == 'TagAll' and not n else 4)
    # $01FE and $01FF hold a live older frame when the caller has just two bytes left.
    if sp == 1:
        assert (mem[0x1fe:0x200] != ram[0x1fe:0x200]) == (mode == 'ceiling')
    else:
        assert mem[0x101+sp:0x200] == ram[0x101+sp:0x200]
    return (cpu.a, cpu.x, cpu.y, cpu.p, cpu.sp, mem[0xac:0xae])


for case in ['tn-cart', 'tn-standalone', 'tndbg-cart', 'tndbg-standalone']:
    variants = {m: load(case, m) for m in directories}
    for mode in ['base', 'both']:
        check_witnesses(variants[mode], mode)
    runs = 0
    for name in ['Sort', 'View', 'Delete', 'Rename', 'TagAll', 'IsTagged', 'RowMarker']:
        indices = [0] if name == 'Sort' else [0, 1, 64] if name == 'TagAll' else range(256)
        starts = [0xff, 3, 1] if name in ['IsTagged', 'RowMarker'] else [0xff, 3]
        for n in indices:
            for sp in starts:
                vals = [run(image, m, name, n, sp) for m, image in variants.items()]
                assert all(v == vals[0] for v in vals[1:]), (case, name, n, sp, vals)
                runs += len(vals)
    print(case, runs, 'runs passed')


def sort64(case, mode):
    # Same raw input order as tn_directory::files(64), prior to FormatDirectoryRow.
    ram, loc = load(case, mode)
    ram[loc['active']] = 64
    want = []
    for j in range(64):
        i = 63-j
        name = f'FILE{i:04}' if i else 'A'
        ext = '' if i % 9 == 0 else ('TXT' if i % 2 else 'BIN')
        mark = ':' if not i % 9 else ' '
        protect = '*' if not i % 5 and i % 9 else ' '
        spaces = ' ' if i % 2 else '  '
        row = f'{protect}{mark}{name:<8}{ext:<3}{spaces}{i*13+1:03}'.encode()
        at = 0x8000 + 18*j
        ram[at:at+18] = row.ljust(18, b'\x9b')
        want.append((mark != ':', name, ext, at))
    cpu = MPU(memory=ram, pc=0x600)
    ram[0x600:0x603] = bytes([0x20, loc['Sort'] & 255, loc['Sort'] >> 8])
    comparisons = helpers = peak = 0
    for _ in range(1_000_000):
        if cpu.pc == 0x603:
            break
        peak = max(peak, 255-cpu.sp)
        comparisons += cpu.pc == loc['Fnamecmp']
        helpers += cpu.pc == loc['ACTIONC.OUTLINE.Scale2']
        cpu.step()
    else:
        raise AssertionError('Sort did not return')
    assert cpu.sp == 255 and peak == 4
    got = [cpu.WordAt(0x70ff + 2*j) for j in range(64)]
    assert got == [r[-1] for r in sorted(want)]
    return comparisons, helpers, cpu.processorCycles - 6


for case in ['tn-cart', 'tn-standalone', 'tndbg-cart', 'tndbg-standalone']:
    baseline = sort64(case, 'base')
    candidate = sort64(case, 'both')
    assert candidate[0] == baseline[0] and candidate[1]-baseline[1] == 2*baseline[0]
    print(case, 'Sort (comparisons, helper calls, cycles)', baseline, candidate)
