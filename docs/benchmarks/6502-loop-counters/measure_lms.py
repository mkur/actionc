"""Measure the generated Plasma updater and compare against assembly."""
import argparse
from collections import Counter
from pathlib import Path
import re
import struct

from py65.devices.mpu6502 import MPU
from measure_masked import load, monitor_output


def frames(stem, system):
    listing = Path(stem + ".asm").read_text()
    raster = listing.split("proc_PLASMA_Raster:\n")[1].split("; ===== END PROC")[0]
    pc = re.search(r"LDA.A global_ATARI_ANTIC_VCOUNT[^\n]*\n +CMP #\$12 +; \$(\w+):", raster)[1]
    command = f"bpc {pc}\n" + "cont\nm 12\n" * 1026 + "quit\n"
    text = monitor_output(stem, system, command)
    stops = re.findall(r"^ *(\d+) +\d+ A=(\w\w) [^\n]*PC=" + pc + ":", text, re.M)
    ticks = [int(x.replace(" ", ""), 16) for x in
             re.findall(r"^0012: (\w\w \w\w \w\w) ", text, re.M)]
    assert len(stops) == len(ticks) == 1026, (len(stops), len(ticks))
    lines = [int(n) for n, _ in stops[1:]]
    values = {int(a, 16) for _, a in stops[1:]}
    gaps = Counter((b - a) % (1 << 24) for a, b in zip(ticks[1:], ticks[2:]))
    print(stem, system, "PC", pc, "lines", min(lines), max(lines), "VCOUNT", sorted(values),
          "ticks", dict(gaps), flush=True)
    return gaps


class Memory(bytearray):
    """Observe only the wave and list accesses during the call."""

    accesses = None

    def observe(self, address, write):
        if self.accesses is not None and (0x4f00 <= address < 0x5900 or 0x6301 <= address < 0x63a1):
            self.accesses.append((write, address))

    def __getitem__(self, address):
        self.observe(address, False)
        return super().__getitem__(address)

    def __setitem__(self, address, value):
        self.observe(address, True)
        super().__setitem__(address, value)


def measure(stem, assembly=False):
    listing = Path(stem + ".asm").read_text()
    image = Path(stem + ".xex")
    ram = Memory(load(image))
    proc = "ApplyWave" if assembly else "ApplyWaveAction"
    lo, hi = (int(s, 16) for s in re.search(
        rf"^; ===== PROC PLASMA\.{proc} \$(\w+)\.\.\$(\w+)", listing, re.M
    ).groups())
    target = int(re.search(r"^; ===== DATA PLASMA\.inactiveDList \$(\w+)", listing, re.M)[1], 16)
    if not assembly:
        for name, addr in zip(("lms", "row", "pixels"), (0xa0, 0xa2, 0xa3)):
            assert f"local_PLASMA_ApplyWaveAction_{name} = ${addr:04X}" in listing
    results = []
    for base in (0x5000, 0x5400):
        for seed in (0, 160, None):
            wave = bytes(((seed + i) if seed is not None else (17 * i)) & 255 for i in range(160))
            ram[0x6301:0x63a1] = wave
            ram[0x4f00:0x5900] = b"\x5a" * 0xa00
            ram[0xa0:0xa4] = b"\xcc" * 4
            # The selector must ignore all other bits, including the low byte.
            struct.pack_into("<H", ram, target, base | (0xfbff if seed is not None else 0))
            expected = ram[0x4f00:0x5900]
            accesses = []
            for i, value in enumerate(wave):
                low = base + 5 + 3 * i
                expected[low - 0x4f00] = value >> 3
                expected[low + 1 - 0x4f00] = 0x60 + ((value >> 2) & 1)
                a, b = (low, low + 1) if assembly else (low + 1, low)
                accesses.extend([(False, 0x6301 + i), (True, a), (True, b)])
            cpu = MPU(memory=ram, pc=lo)
            cpu.sp = 0xfd
            ram[0x1fe:0x200] = b"\xff\x05"
            ram.accesses = []
            crossings = 0
            while cpu.pc != 0x600:
                pc = cpu.pc
                assert lo <= pc < hi and cpu.processorCycles < 50_000
                op = ram[pc]
                cpu.step()
                if op in (0x90, 0xb0, 0xd0, 0xf0) and (pc + 2) >> 8 != cpu.pc >> 8:
                    crossings += 1
            assert ram.accesses == accesses and cpu.sp == 255
            ram.accesses = None
            assert ram[0x4f00:0x5900] == expected
            assert ram[0x6301:0x63a1] == wave
            if not assembly:
                assert ram[0xa0:0xa4] == struct.pack("<HBB", base + 484, 160, wave[-1] >> 2)
                results.append((cpu.a, cpu.x, cpu.y, cpu.p, cpu.sp, ram[0xa0:0xa4]))
            if seed is None:
                print(stem, proc, f"list=${base:04x} entry=${lo:04x}", image.stat().st_size,
                      hi - lo, cpu.processorCycles, "branch crossings", crossings, flush=True)
    return results


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O so the checks execute")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stem", help="path to the .asm and .xex pair without extension")
    parser.add_argument("--baseline", help="optional pre-change Action! stem")
    parser.add_argument("--frames", action="store_true", help="standalone Atari800 timing")
    args = parser.parse_args()
    measure(args.stem, assembly=True)
    selected = measure(args.stem)
    if args.baseline:
        assert measure(args.baseline) == selected
    if args.frames:
        for system in ("pal", "ntsc"):
            if args.baseline:
                frames(args.baseline, system)
            assert frames(args.stem, system) == {1: 1024}
