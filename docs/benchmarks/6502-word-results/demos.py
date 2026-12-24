"""Measure the linked Bobs frame and both Plasma updaters with py65."""
import csv
from pathlib import Path
import re
from struct import unpack_from
import sys
from py65.devices.mpu6502 import MPU
sys.path.insert(0, str(Path(__file__).parent.parent / '6502-codegen-refresh'))
from calls import blit


class Memory(bytearray):
    def __init__(self):
        super().__init__(65536)
        self.writes = []

    def __setitem__(self, addr, value):
        if isinstance(addr, int) and 0x0f00 <= addr < 0x7000:
            self.writes.append((addr, value))
        super().__setitem__(addr, value)


def load(folder, case):
    listing = (folder/(case+'.asm')).read_text()
    image = (folder/(case+'.xex')).read_bytes()
    start, end = unpack_from('<HH', image, 2)
    assert end - start + 13 == len(image)
    ram = Memory()
    ram[start:end+1] = image[6:-6]
    if case.endswith('-cart'):
        ram[0xa000:0xb000] = Path('roms/action.rom').read_bytes()[0x1010:0x2010]

    def call(proc, arg=0):
        ram.writes.clear()
        entry = int(re.search(r'^; ===== PROC ' + re.escape(proc) + r' \$(\w+)', listing, re.M)[1], 16)
        cpu = MPU(memory=ram, pc=entry)
        cpu.a, cpu.sp = arg, 0xfd
        ram[0x1fe:0x200] = b'\xff\x07'
        while cpu.pc != 0x800:
            assert cpu.processorCycles < 1000000 and ram[cpu.pc] != 0
            cpu.step()
        assert cpu.sp == 255 and len(ram) == 65536
        return cpu.processorCycles

    return listing, ram, call


def bobs(folder):
    _, ram, call = load(folder, 'bobs-standalone')
    for method in ('BuildShiftedBobs', 'BuildRowOffsets', 'SelectEffect'):
        call('UNLIMITED_BOBS.'+method)
    ram[0x3010:0x4e10] = bytes(40*192)
    elapsed = call('UNLIMITED_BOBS.DrawFrame', 1)
    assert len(ram.writes) == 8*16*3
    assert all(0x3010 <= pc < 0x4e10 for pc, _ in ram.writes)
    return elapsed, ram.writes


def plasma(folder, routine):
    listing, ram, call = load(folder, 'plasma-cart')
    inactive = int(re.search(r'^; ===== DATA PLASMA.inactiveDList \$(\w+)', listing, re.M)[1], 16)
    for ptr, bias in [(0x5400, 0), (0x5000, 160), (0x22ff, 0), (0x55ff, 160)]:
        ram[inactive:inactive+2] = ptr.to_bytes(2, 'little')
        expected = []
        for y in range(160):
            v = ((y+bias)*17) & 255
            ram[0x6301+y] = v
            addr = 0x5005 + (ptr & 1024) + 3*y
            expected.extend([(addr, v >> 3), (addr+1, 0x60 + ((v >> 2) & 1))])
        elapsed = call('PLASMA.'+routine)
        assert sorted((a, v) for a, v in ram.writes if 0x5000 <= a < 0x5800) == expected
        if ptr == 0x5400:
            first = elapsed
    return first


def pmadr(folder, case):
    listing, ram, call = load(folder, case)
    def data(name):
        return int(re.search(r'^; ===== DATA PM_'+name+r' \$(\w+)', listing, re.M)[1], 16)
    base = data('BaseAdr')
    ram[base:base+2] = b'\xf1\x70'
    total = 0
    for mode in (1, 2):
        ram[data('Mode')] = mode
        stride = 256 if mode == 1 else 128
        for n in range(256):
            total += call('PMAdr', n)
            index = n & 7
            want = 0x70f1 + (3 + (index+1 if index < 4 else 0)) * stride
            assert unpack_from('<H', ram, 0xa0)[0] == want
    return total


work = Path(sys.argv[1])
variants = ('control', 'arithmetic', 'all')
frames = [bobs(work/v) for v in variants]
assert frames[0][1] == frames[1][1] == frames[2][1]
with (work/'demos.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow(['routine', *variants])
    writer.writerow(['DrawFrame', *(f[0] for f in frames)])
    for name in ('ApplyWave', 'ApplyWaveAction'):
        writer.writerow([name, *(plasma(work/v, name) for v in variants)])
    for name in ('pmg-dm1', 'pmg-dm2', 'music'):
        for rt in ('cart', 'standalone'):
            case = name+'-'+rt
            writer.writerow([case+'.PMAdr', *(pmadr(work/v, case) for v in variants)])
    for case in ('boing-cart', 'boing-standalone', 'lander-cart', 'lander-standalone'):
        trials = [blit(work/v, case) for v in variants]
        assert all(t[2] == 58 for t in trials)
        for i, label in enumerate(('aligned', 'crossing'), 3):
            writer.writerow([case+'.'+label, *(t[i] for t in trials)])
