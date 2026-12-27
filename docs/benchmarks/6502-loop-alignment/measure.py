"""Profile taken branches of bounded workloads, with NMOS page timing."""

import json
import re
import sys
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

from py65.devices.mpu6502 import MPU

if not __debug__:
    raise RuntimeError("Run the audit with assertions enabled")
work = Path(sys.argv[1]).resolve()
suites = ("bench", "full", "nongraphics")
kernels = ("SIEVE1899", "SIEVE1028", "BSORT", "GUESSING", "COUNTDOWN_FOR", "COUNTDOWN_WHILE")
timed = ("FLAMES_POINTER", "FLAMES_ARRAY", "QR_1D", "YOSHPLUS")


def jobs():
    for rt in ("cart", "standalone"):
        for suite in suites:
            for proc in kernels:
                yield f"{suite}-{rt}", f"BENCH.{proc}.Run"
            for proc in timed:
                if suite != "nongraphics" or proc == "YOSHPLUS":
                    yield f"{suite}-{rt}", f"BENCH.{proc}.Run"
        yield "lander-" + rt, "LANDER.BlitXor"
        yield "kalscope-" + rt, "InitGr8"
        for variant in ["tn", "tndbg"]:
            for proc in ["Init", "FormatDirectoryRow", "SwapScr"]:
                yield variant + "-" + rt, proc
    for proc in ("BuildRowOffsets", "BuildShiftedBobs", "BuildDisplayLists"):
        yield "bobs-standalone", "UNLIMITED_BOBS." + proc
    yield "plasma-cart", "PLASMA.BuildDLists"
    yield "plasma-cart", "PLASMA.FillPage"


def procedures(text):
    return [
        (int(lo, 16), int(hi, 16), name)
        for name, lo, hi in re.findall(
            r"^; ===== PROC (.+?) \$([\dA-F]{4})\.\.\$([\dA-F]{4})", text, re.MULTILINE
        )
        if lo != hi
    ]


def run(xex, name, start, end, listing=""):
    origin = int.from_bytes(xex[2:4], "little")
    assert len(xex) == int.from_bytes(xex[4:6], "little") - origin + 13
    ram = bytearray(65536)
    ram[origin : origin + len(xex) - 12] = xex[6:-6]
    ram[0x1FE:0x200] = b"\xff\x05"
    ram[0x69:0x6B] = b"\x00\xa0"
    cpu = MPU(memory=ram, pc=start)
    cpu.sp = 253
    skipped = 0
    clock = None
    if name.split(".")[0] == "BENCH" and name.split(".")[1] in timed:
        # Price exactly 100 complete iterations. No display setup, timer
        # interrupt, OS calls or frame-rate inference.
        clock = ram.index(b"\xa5\x14\xc9", start, end)
        cpu.pc = clock
        ram[0x58:0x5A] = b"\0\x60"
        ram[0xD20A] = 9
        if ".QR_1D." in name:
            pc = ram.index(b"\xa5\x58", start, clock)
            cpu.pc = pc
        remaining = 100
    if name == "FormatDirectoryRow":
        assert ram[start] == 0xAD
        source = int.from_bytes(ram[start + 1 : start + 3], "little")
        ram[source : source + 2] = b"\xf8\x70"
        ram[0x70F8:0x710A] = b"  DOCUMENTACT 123\x9b"
    if name == "SwapScr":

        def addr(label):
            return int(
                re.search(rf"^{label}:\n +[.]BYTE .*; \$([\dA-F]{{4}}):", listing, re.MULTILINE)[1],
                16,
            )

        table = addr("global_quickmul")
        for y in range(24):
            ram[table + y], ram[table + y + 24] = 40 * y % 256, 40 * y // 256
        ram[addr("local_SwapScr_firstTime")] = 0
        ram[addr("local_SwapScr_scrnum")] = 1
        for p, a in [
            (addr("local_SwapScr_buffer"), 0x7400),
            (addr("global_linebuf"), 0x7800),
            (0x58, 0x7000),
        ]:
            ram[p : p + 2] = a.to_bytes(2, "little")
        front = bytes(x % 256 for x in range(960))
        back = bytes(255 - v for v in front)
        ram[0x7000:0x73C0], ram[0x7400:0x77C0] = front, back
    if name == "LANDER.BlitXor":
        cpu.a, cpu.x, cpu.y, ram[0xA3] = 0xF8, 0x60, 0xF0, 0x71
        ram[0x71F0:0x7220] = bytes(range(1, 49))
        ram[0x60F8:0x62D8] = bytes([0xAB]) * 480
    if name == "PLASMA.FillPage":
        assert ram[start] == 0x20 and ram[start + 3 : start + 6] == bytes([224, 0, 4])
        cpu.pc += 6  # already captured input, skip SArgs and its descriptor
        ram[0xE0:0xE5] = bytes([0, 96, 0, 112, 64])
        ram[0x7000:0x7040] = bytes(range(64))
    events = Counter()
    sieve = name.startswith("BENCH.SIEVE")
    while cpu.pc != 0x600:
        pc = cpu.pc
        if pc == clock:
            if not remaining:
                break
            remaining -= 1
        assert cpu.processorCycles < 100_000_000, (name, hex(pc))
        if name.startswith("BENCH."):
            assert start <= pc < end
        op = ram[pc]
        if op == 0x20 and (sieve or name == "InitGr8"):
            if sieve:
                assert (cpu.a, cpu.x, cpu.y, ram[0xA3], ram[0xA4]) == (0, 128, 0, 32, 1)
                ram[0x8000:0xA000] = b"\1" * 8192
            elif skipped == 4:
                assert (cpu.a, cpu.x, ram[0x84], ram[0x85]) == (111, 0, 32, 0)
                cpu.a, cpu.x = 111 * 32 % 256, 111 * 32 // 256
            cpu.processorCycles += 6
            cpu.pc += 3
            skipped += 1
        else:
            cpu.step()
            if op & 31 == 16 and cpu.pc != pc + 2:
                events[pc] += 1
    if clock:
        assert cpu.sp == 253 and ram[0xCB:0xD0] == bytes([0, 0, 1, 0, 0])
    else:
        assert cpu.sp == 255 and skipped == (10 if sieve else 5 if name == "InitGr8" else 0)
    if name == "FormatDirectoryRow":
        assert ram[0x70F8:0x710A] == bytes([0, 0]) + bytes(
            v - 32 for v in b"DOCUMENT"
        ) + b"|" + bytes(v - 32 for v in b"ACT") + b"|" + bytes(v - 32 for v in b"123")
    if name == "SwapScr":
        assert ram[0x7000:0x73C0] == back and ram[0x7400:0x77C0] == front
    if sieve:
        odd = "1899" in name
        flags = bytearray([1] * 8192)
        for i in range(8192) if odd else range(2, 92):
            if flags[i]:
                stride = i * 2 + 3 if odd else i
                for j in range(i + stride, 8192, stride):
                    flags[j] = 0
        assert ram[0x8000:0xA000] == flags
        count = 0xE0 if odd else 0xE6
        assert int.from_bytes(ram[count : count + 2], "little") == (1899 if odd else 1028)
    if ".BSORT." in name:
        assert ram[0x8000:0x80FF] == bytes(range(1, 256))
    if ".GUESSING." in name:
        matches = int.from_bytes(ram[start + 3 : start + 5], "little")
        assert int.from_bytes(ram[matches : matches + 2], "little") == 1000
    if ".COUNTDOWN_" in name:
        assert ram[0xCB:0xD2] == bytes([255 if "WHILE" in name else 0]) * 7
    if name == "LANDER.BlitXor":
        assert all(
            ram[0x60F8 + i] == (0xAB ^ (i // 40 * 4 + i % 40 + 1) if i % 40 < 4 else 0xAB)
            for i in range(480)
        )
    if name == "PLASMA.FillPage":
        assert ram[0x6000:0x6100] == bytes(range(64)) * 4
    return cpu.processorCycles, dict(events)


def profile(job):
    case, proc = job
    stem = work / "images" / case
    text = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    [(start, end)] = [(a, b) for a, b, n in procedures(text) if n == proc]
    cycles, taken = run(stem.with_suffix(".xex").read_bytes(), proc, start, end, text)
    print(case, proc, cycles, flush=True)
    return {"case": case, "proc": proc, "cycles": cycles, "taken": taken}


if __name__ == "__main__":
    assert __debug__
    with Pool(4) as pool:
        results = pool.map(profile, jobs(), chunksize=1)
    (work / "profiles.json").write_text(json.dumps(results))
