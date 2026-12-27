"""Linked store checks for release builds. MADS supplies relocated labels."""
import sys
from pathlib import Path

from py65.devices.mpu6502 import MPU

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from path import run


def real(base, labels):
    # Supply a controlled FASC result, including a zero-prefixed mantissa.
    for source in (b"000123.45", b"01", b"-3.1", b"0000.001"):
        for dest in (0x6000, 0x60FE):
            ram = base.copy()
            ram[0x600:0x603] = b"\x20" + labels["PROC_STRR"].to_bytes(2, "little")
            ram[dest - 1:dest + 18] = b"\xa5" * 19
            ram[0xA3] = dest >> 8
            cpu = MPU(memory=ram)
            cpu.a, cpu.x, cpu.y = 0, 0x62, dest & 255
            run(cpu, 0x600, 0xD8E6)
            ram[0xD8E6] = 0x60
            ram[0xF3:0xF5] = b"\xfc\x62"
            ram[0x62FC:0x62FC + len(source)] = source
            ram[0x62FB + len(source)] |= 128
            run(cpu, 0xD8E6, 0x603)
            value = source.lstrip(b"0")
            assert ram[dest - 1:dest + 18] == (
                bytes([0xA5, len(value)]) + value + b"\xa5" * (17 - len(value))
            )


def qr(base, labels):
    # Begin immediately after Graphics, at the volatile word input.
    check = labels["LOC_BENCH_QR_1D_RUN_1"]
    start = base.index(b"\xa5\x58", labels["PROC_BENCH_QR_1D_RUN"], check)
    qr = labels["GLOBAL_BENCH_QR_1D_QR"]
    for screen in (0x6000, 0x60F7):
        ram = base.copy()
        ram[0x58:0x5A] = screen.to_bytes(2, "little")
        expected = bytearray([0xA5] * 352)
        ram[screen - 1:screen + 351] = expected
        for i in range(175):
            expected[1 + i + 5 * (i // 5)] = ram[qr + i]
        cpu = MPU(memory=ram)
        run(cpu, start, check)
        for _ in range(10000):
            cpu.step()
            if cpu.pc == check:
                break
        assert cpu.pc == check
        assert ram[screen - 1:screen + 351] == expected
        assert ram[0xE2] == 175
        assert int.from_bytes(ram[0xE0:0xE2], "little") == screen + 175
