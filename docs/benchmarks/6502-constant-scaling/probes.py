"""Measure isolated leaf procedures with their real linked providers.

Run from the repository root with two release actionc binaries. Values
in the fixed output region, including the unused result and guards, are
checked independently of the compiler.
"""
import csv
from itertools import product
from pathlib import Path
import re
from struct import unpack_from
import subprocess
import sys
from tempfile import TemporaryDirectory

from py65.devices.mpu6502 import MPU


def cases():
    yield "shift3", "standalone", "wide=CARD(idx) LSH 3", 8, False
    yield "wide8", "standalone", "wide=CARD(idx)*8", 8, False
    yield "wide7", "standalone", "wide=CARD(idx)*7", 7, False
    yield "low20", "standalone", "small=idx*20+1", 20, True
    yield "wide255", "standalone", "wide=CARD(idx)*255", 255, False
    yield "low20", "cart", "small=CARD(idx)*20+1", 20, True
    yield "wide7", "cart", "wide=7*CARD(idx)", 7, False
    yield "wide40", "standalone", "wide=40*CARD(idx)", 40, False


def measure(binary, root, runtime, expr, factor, low):
    src, listing, image = (root / f"main.{ext}" for ext in ("act", "asm", "xex"))
    src.write_text(f"BYTE idx=$4600,small=$4601 CARD wide=$4602 PROC Main() {expr} RETURN\n")
    subprocess.run([binary, "--mode", "mir6502", "--runtime", runtime,
                    "--listing", listing, "-o", image, src], check=True)
    data = image.read_bytes()
    text = listing.read_text()
    match = re.search(r"^; ===== PROC Main \$(\w+)\.\.\$(\w+)", text, re.M)
    entry, limit = (int(s, 16) for s in match.groups())
    helper = " ".join(re.findall(r"^; Runtime binding: (Mult\w+)", text, re.M)) or "-"
    ram = bytearray(65536)
    start, end = unpack_from("<HH", data, 2)
    assert len(data) == end - start + 13
    ram[start:end + 1] = data[6:-6]
    if runtime == "cart":
        ram[0xa000:0xb000] = Path("roms/action.rom").read_bytes()[0x1010:0x2010]
    ticks = []
    for value, carry, overflow in product(range(256), range(2), range(2)):
        ram[0x45ff:0x4605] = bytes([19, value, 193, 53, 24, 201])
        ram[0x1fe:0x200] = bytes([255, 5])
        cpu = MPU(memory=ram, pc=entry)
        cpu.sp = 0xfd
        cpu.p = carry | (overflow << 6) | 32
        while cpu.pc != 0x600:
            cpu.step()
            assert cpu.processorCycles < 4000, (expr, runtime, cpu.pc)
        ticks.append(cpu.processorCycles)
        wide = 0x1835 if low else factor * value
        small = (factor * value + 1) & 255 if low else 193
        want = bytes([19, value, small, wide & 255, wide >> 8, 201])
        assert cpu.sp == 255 and ram[0x45ff:0x4605] == want, (expr, runtime, value, carry, overflow)
    return len(data), limit - entry, helper, min(ticks), max(ticks)


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 3:
        raise SystemExit("Run python3 probes.py BASE_ACTIONC FINAL_ACTIONC with assertions enabled")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["probe", "runtime", "build", "xex_bytes", "routine_bytes",
                     "provider", "min_cycles", "max_cycles"])
    with TemporaryDirectory() as work:
        for case, rt, statement, k, narrow in cases():
            for tag, tool in zip(("base", "final"), sys.argv[1:]):
                result = measure(tool, Path(work), rt, statement, k, narrow)
                writer.writerow([case, rt, tag, *result])
