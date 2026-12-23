"""Measure standalone routine calls with RAM buffers in py65."""
import csv
from pathlib import Path
import re
from struct import pack, unpack_from
import sys
from py65.devices.mpu6502 import MPU


def call(root, case, proc, args, setup, key=None):
    text = (root / (case + '.asm')).read_text()
    image = (root / (case + '.xex')).read_bytes()
    start, end = unpack_from('<HH', image, 2)
    assert len(image) == end - start + 13
    match = re.search(r'^; ===== PROC ' + re.escape(proc) +
                      r' \$(\w+)\.\.\$(\w+)(?: entry \$(\w+))?', text, re.M)
    pc, limit = int(match[3] or match[1], 16), int(match[2], 16)
    ram = bytearray(65536)
    ram[start:end+1] = image[6:-6]
    if case.endswith('-cart'):
        ram[0xa000:0xb000] = Path('roms/action.rom').read_bytes()[0x1010:0x2010]
    if key is not None:
        getchar = int(re.search(r'^; ===== PROC Getchar \$(\w+)', text, re.M)[1], 16)
        ram[getchar:getchar+3] = bytes([0xa9, key, 0x60])
    setup(ram)
    ram[0x11] = 255
    cpu = MPU(memory=ram, pc=pc)
    cpu.a, cpu.x, cpu.y = args[:3]
    ram[0xa3:0xa0+len(args)] = args[3:]
    cpu.sp = 0xfd
    ram[0x1fe:0x200] = b'\xff\x1f'
    while cpu.pc != 0x2000:
        assert cpu.processorCycles < 500000 and ram[cpu.pc] != 0
        cpu.step()
    assert cpu.sp == 255 and len(ram) == 65536
    return ram, cpu, limit-pc


def blit(root, case):
    copy = case.startswith('boing')
    proc, h, w = ('BOING.Blit', 52, 12) if copy else ('LANDER.BlitXor', 12, 4)
    costs = []
    for src, dst in [(0x7000, 0x9000), (0x70ff, 0x90fe)] + [
            (0x70ff, 0x70ff + d) for d in (-1, 0, 1)]:
        expected = bytearray([0x5a] * 0x3000)
        expected[src-0x7000:src-0x7000+h*w] = bytes((17*i+3) & 255 for i in range(w*h))

        def setup(ram):
            ram[0x7000:0xa000] = expected

        ram, cpu, size = call(root, case, proc, pack('<HH', dst, src), setup)
        for i in range(h*w):
            at = dst - 0x7000 + (i//w)*40 + i%w
            expected[at] = (0 if copy else expected[at]) ^ expected[src-0x7000+i]
        assert ram[0x7000:0xa000] == expected
        costs.append(cpu.processorCycles)
    return [case, root.name, size, *costs[:2]]


def keys(root, case):
    costs = []
    for key in (97, 98):
        def setup(ram):
            ram[0x7000:0x7003] = bytes([2, 97, 98])
            ram[0x7500] = 1

        ram, cpu, size = call(root, case, 'Range', pack('<HBH', 0x7000, 5, 0x7500), setup, key)
        assert cpu.a == key and ram[0x7500] == (key-97)*2
        costs.append(cpu.processorCycles)
    return [case, root.name, size, *costs]


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Run without -O')
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow('case build body_bytes aligned_or_left_cycles crossing_or_right_cycles'.split())
    for game in ['boing', 'lander', 'tn']:
        for rt in ['standalone', 'cart']:
            case = game + '-' + rt
            for name in ['optimized', 'mir6502', 'counter', 'indexed', 'indexed-counter', 'direct']:
                root = Path(sys.argv[1]) / name
                if (root / (case+'.asm')).exists() and not (game == 'tn' and name == 'optimized'):
                    writer.writerow((keys if game == 'tn' else blit)(root, case))
