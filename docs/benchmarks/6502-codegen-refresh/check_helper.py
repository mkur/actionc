"""Check both compiler-generated multiply routines at their actual linked addresses."""
from pathlib import Path
import re
import sys
from py65.devices.mpu6502 import MPU


def multiply(folder):
    asm = (folder / 'robot-standalone.asm').read_text()
    image = (folder / 'robot-standalone.xex').read_bytes()
    code = bytearray(65536)
    assert image[2:4] == b'\x00\x30'
    code[0x3000:0x3000+len(image)-12] = image[6:-6]
    pc = int(re.search(r'^; ===== PROC ACTION.RUNTIME.ACTIONC::MultB \$(\w+)', asm, re.M)[1], 16)
    cpu = MPU(memory=code, pc=pc)
    code[0x1fe:0x200] = b'\xff\x1f'
    seed = bytes(range(0x81, 0x89))
    times = []
    flags = []
    for a in range(256):
        for x in range(256):
            cpu.pc, cpu.sp, cpu.a, cpu.x, cpu.y = pc, 0xfd, a, x, 159
            cpu.p = cpu.UNUSED | cpu.CARRY  # binary arithmetic
            code[0x81:0x89] = seed
            start = cpu.processorCycles
            while cpu.pc != 0x2000:
                cpu.step()
                assert cpu.processorCycles - start < 1000
            lo, hi = a*x % 256, a*x // 256
            assert (cpu.a, cpu.x, cpu.y, cpu.sp) == (lo, hi, 0, 0xff)
            assert code[0x81:0x89] == bytes([0x81, 0, a, 0, 0x85, lo, hi, 0x88])
            times.append(cpu.processorCycles - start)
            flags.append(cpu.p)
    print(folder, min(times), sum(times)/len(times), max(times))
    return times, flags


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Run without -O')
    before, after = [multiply(Path(d)) for d in sys.argv[1:]]
    assert all(x < y for x, y in zip(after[0], before[0]))
    changes = [x ^ y for x, y in zip(before[1], after[1])]
    assert all(c in (0, MPU.OVERFLOW) for c in changes)
    print('V differs for', sum(c != 0 for c in changes), 'pairs')
