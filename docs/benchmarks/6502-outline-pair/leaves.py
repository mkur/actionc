"""Call each new leaf with the last stack pair available, independently of the TN VM."""
from pathlib import Path
import re
from py65.devices.mpu6502 import MPU
from run import cases, work


def check(stem):
    image = stem.with_suffix('.xex').read_bytes()
    text = stem.with_suffix('.asm').read_text()
    origin = 0x2c00
    assert image[:4] == b'\xff\xff\x00\x2c'
    end = int.from_bytes(image[4:6], 'little') + 1
    assert end - origin + 12 == len(image)
    ram = bytearray(65536)
    ram[origin:end] = image[6:-6]
    found = re.findall(r'^; ===== PROC ACTIONC\.OUTLINE\.Pair(\d+) \$([0-9A-F]{4})', text, re.M)
    assert len(found) == (1 if stem.parent.name in ['small', 'second'] else 2)
    for rank, address in found:
        pc = int(address, 16)
        name = {'1': 's', '2': 'currentDir'}[rank]
        cell = int(text.split(f'global_{name}:\n')[1].split('; $')[1][:4], 16)
        expected = b'\xad' + cell.to_bytes(2, 'little') + b'\x85\xac\xad'
        expected += (cell+1).to_bytes(2, 'little') + b'\x85\xad\x60'
        assert ram[pc:pc+11] == expected
        ram[0x600:0x603] = b'\x20' + pc.to_bytes(2, 'little')
        ram[0x100:0x200] = bytes([0xcd])*256
        cpu = MPU(memory=ram)
        for high in range(256):
            ram[cell:cell+2] = bytes([255-high, high])
            ram[0xab:0xaf] = bytes([0x51, 0xee, 0xee, 0x61])
            cpu.pc, cpu.sp, cpu.a, cpu.x, cpu.y = 0x600, 1, 0x8c, high, 255-high
            initial = cpu.p = 0x30 | (high & 0x4d)
            cpu.step()
            assert (cpu.pc, cpu.sp) == (pc, 0xff)
            for _ in range(5):
                cpu.step()
            assert (cpu.pc, cpu.sp, cpu.a, cpu.x, cpu.y) == (0x603, 1, high, high, 255-high)
            assert cpu.p == initial | (high & 0x80) | (2 if high == 0 else 0)
            assert ram[0xab:0xaf] == bytes([0x51, 255-high, high, 0x61])
            assert ram[0x102:0x200] == bytes([0xcd])*254
    return 256 * len(found)


runs = sum(check(work / mode / row['case']) for row in cases if row['case'].startswith('tn')
           for mode in ('second', 'small', 'pairs', 'all'))
print(runs, 'linked leaf calls passed')
