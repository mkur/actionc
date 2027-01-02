"""Small py65 host for standalone POKEY program and VBI checks."""
import os
from pathlib import Path
import struct
import subprocess

from py65.devices.mpu6502 import MPU

ROOT = Path(__file__).resolve().parents[2]
INIT_WRITES = [(1, 0), (17, 0), (15, 3), (31, 3)]


def expected_writes(raw, tick):
    """The two chips share five columns, then receive three each."""
    i = tick * 11
    result = []
    for j, r in enumerate((8, 4, 5, 6, 7)):
        result.extend([(r, raw[i + 6 + j]), (r + 16, raw[i + 6 + j])])
    result.extend(zip((0, 2, 3, 16, 18, 19), raw[i:i + 6]))
    return result


def compile_host(directory, source, mode, module_path=None):
    path = directory / "host.act"
    path.write_text(source, encoding="ascii")
    compiler = os.environ.get("ACTIONC", ROOT / "target/release/actionc")
    subprocess.run([compiler, "--mode", mode, "--runtime", "standalone",
                    "--module-path", module_path or directory,
                    "-o", path.with_suffix(".xex"), path],
                   check=True)
    return path.with_suffix(".xex").read_bytes()


class Atari(list):
    """Model writes, a primary RANDOM source and delayed mono reset."""

    def __init__(self, stereo=True, ntsc=False, constant=None):
        super().__init__([0] * 65536)
        self.cpu = MPU(memory=self)
        self.stereo = stereo
        self.constant = constant
        self.reset = None
        self.samples = []
        self.trace = []
        self[0x11] = 0xff  # BREAK released
        self[0xd014] = 15 if ntsc else 1

    def __setitem__(self, addr, value):
        if isinstance(addr, int) and 0xd200 <= addr < 0xd220:
            self.trace.append((addr - 0xd200, value))
            if addr == 0xd21f:
                self.reset = None if value else self.cpu.processorCycles
        super().__setitem__(addr, value)

    def __getitem__(self, addr):
        if addr == 0xd20a:
            delay = None if self.reset is None else self.cpu.processorCycles - self.reset
            self.samples.append(delay)
            if self.constant is not None:
                return self.constant
            if not self.stereo and delay is not None and delay >= 18:
                return 0xff
            return (0xff, 0x37, 0xb5)[(len(self.samples) - 1) % 3]
        if isinstance(addr, int) and 0xd210 <= addr < 0xd220:
            raise AssertionError(f"unexpected second POKEY read at ${addr:04X}")
        return super().__getitem__(addr)

    def load(self, image):
        marker, first, last = struct.unpack_from("<HHH", image)
        assert marker == 0xffff and len(image) == last - first + 13
        assert image[-6:-2] == struct.pack("<HH", 0x2e2, 0x2e3)
        self[first:last + 1] = image[6:-6]
        return int.from_bytes(image[-2:], "little")

    def run(self, start, stop, limit=1500):
        self.trace.clear()
        cpu = self.cpu
        cpu.pc = start
        before = cpu.processorCycles
        while cpu.pc != stop:
            cpu.step()
            assert cpu.processorCycles - before < limit, hex(cpu.pc)
        return cpu.processorCycles - before
