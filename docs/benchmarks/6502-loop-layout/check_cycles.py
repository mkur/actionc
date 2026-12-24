"""Optional independent NMOS cycle check. Skip fill helpers, which are outside the timed body."""
import csv
from multiprocessing import Pool
from pathlib import Path
from struct import unpack_from
import sys
from py65.devices.mpu6502 import MPU


def check(pair):
    line, row = pair
    build, kernel, path, start, end = line.split("\t")
    assert (build, kernel) == (row["build"], row["kernel"])
    lo, hi = int(start, 16), int(end, 16)
    data = Path(path).read_bytes()
    memory = bytearray(65536)
    offset = 0
    while offset < len(data):
        if data[offset:offset+2] == b"\xff\xff":
            offset += 2
        a, b = unpack_from("<HH", data, offset)
        offset += 4
        size = b - a + 1
        memory[a:b+1] = data[offset:offset+size]
        offset += size
    assert offset == len(data)
    if build == "oscar":
        memory[0xa1:0xa3] = bytes([0xfe, 0x77])
    cpu = MPU(memory=memory, pc=lo)
    cpu.x = 0xff
    fills = 0
    while True:
        assert lo <= cpu.pc < hi
        op = memory[cpu.pc]
        if op == 0x20:
            # Each caller defines the registers and flags it uses after this JSR.
            memory[0x8000:0xa000] = b"\x01" * 8192
            cpu.processorCycles += 6
            cpu.pc += 3
            fills += 1
        else:
            cpu.step()
        if op == 0x60:
            break
        assert cpu.processorCycles < 20_000_000
    assert fills == (0 if kernel == "BSORT" else 10)
    assert cpu.processorCycles == int(row["local_model"]), (build, kernel, cpu.processorCycles, row)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O")
    out = Path(sys.argv[1])
    lines = (out / "entries.txt").read_text().splitlines()
    with (out / "results.csv").open(newline="") as f, Pool(4) as pool:
        pool.map(check, zip(lines, csv.DictReader(f), strict=True))
    print(f"Matched {len(lines)} local cycle totals")
