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
