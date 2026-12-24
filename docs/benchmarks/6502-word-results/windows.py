"""Execute each proposed replacement in isolation, using bytes from both assembled images."""
from collections import defaultdict
import csv
from pathlib import Path
from struct import unpack_from
import sys
from py65.devices.mpu6502 import MPU


class Bus(bytearray):
    def __init__(self):
        super().__init__(65536)
        self.writes = []

    def __setitem__(self, addr, value):
        self.writes.append((addr, value))
        super().__setitem__(addr, value)


def decode(folder, case, pc, count):
    image = (folder/(case+'.xex')).read_bytes()
    start, end = unpack_from('<HH', image, 2)
    assert end-start+13 == len(image)
    offset = 6+pc-start
    result = []
    for _ in range(count):
        opcode = image[offset]
        # All absolute forms in these windows end in $D. Others take one byte.
        assert opcode & 15 in (5, 9, 13)
        length = 3 if opcode & 15 == 13 else 2
        result.append(image[offset:offset+length])
        offset += length
    return result


def address(instr):
    return int.from_bytes(instr[1:], 'little')


def run(cpu, count, value, flags):
    cpu.pc, cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p = 0xc000, value, 17, 211, 0xfd, flags
    cpu.memory.writes.clear()
    start = cpu.processorCycles
    for _ in range(count):
        cpu.step()
    return (cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p), cpu.processorCycles-start, cpu.memory.writes.copy()


work = Path(sys.argv[1])
delta = defaultdict(int)
before, after = MPU(memory=Bus()), MPU(memory=Bus())
pairs = 0
for site in csv.DictReader(open(work/'sites.csv')):
    if site['status'] != 'trial':
        continue
    case = site['case']
    pc = int(site['first_store'], 16)
    old = decode(work/'control', case, pc, 8)
    new = decode(work/'all', case, pc-delta[case], 4)
    assert new == [old[i] for i in (5, 1, 2, 7)]
    delta[case] += int(site['bytes'])
    for cpu, code in ((before, old), (after, new)):
        data = b''.join(code)
        cpu.memory[0xc000:0xc000+len(data)] = data
    used = sorted({address(inst) for inst in old if inst[0] & 15 != 9})
    assert max(used) < 0xc000
    for value in range(256):
        for cv in (0, 1, 64, 65):
            for i, addr in enumerate(used):
                before.memory[addr] = after.memory[addr] = (value*(2*i+1)+73*i+cv) & 255
            flags = cv | 0x20 | (0x82 if value & 1 else 0)
            a, t, writes = run(before, 8, value, flags)
            b, u, result = run(after, 4, value, flags)
            assert a == b and t-u == int(site['cycles'])
            assert [adr for adr, _ in writes] == [address(old[k]) for k in (0, 3, 5, 7)]
            assert result == writes[2:]
            pairs += 1
print(f'{pairs} paired executions across {len(delta)} images')
