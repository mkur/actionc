"""Small py65 comparisons for the linked loops outside the three timed kernels."""
from pathlib import Path
import re
from struct import unpack_from
import sys

from py65.devices.mpu6502 import MPU


def load(directory, case):
    stem = Path(directory) / "mir6502" / case
    data = stem.with_suffix(".xex").read_bytes()
    memory = bytearray(65536)
    offset = 0
    while offset < len(data):
        if data[offset:offset+2] == b"\xff\xff":
            offset += 2
        lo, hi = unpack_from("<HH", data, offset)
        offset += 4
        size = hi + 1 - lo
        assert size > 0 and offset + size <= len(data)
        memory[lo:hi+1] = data[offset:offset+size]
        offset += size
    return memory, stem.with_suffix(".asm").read_text()


def procedure(directory, case, name):
    memory, listing = load(directory, case)
    [start] = re.findall(rf"^; ===== PROC {re.escape(name)} \$(\w+)\.\.", listing, re.M)
    memory[0x69:0x6b] = b"\x00\xa0"  # KALSCOPE's RAMTOP word
    memory[0x1fe:0x200] = b"\xff\x05"  # RTS to $0600
    initial = memory.copy()
    cpu = MPU(memory=memory, pc=int(start, 16))
    cpu.sp = 253
    skipped = 0
    while cpu.pc != 0x600:
        if name == "InitGr8" and memory[cpu.pc] == 0x20:
            # Exclude Graphics, SetColor twice and Zero on both runtimes.
            # Display RAM starts cleared. This measures only the local work.
            cpu.pc += 3
            skipped += 1
        else:
            cpu.step()
        assert cpu.processorCycles < 500_000
    assert cpu.sp == 255 and skipped == (4 if name == "InitGr8" else 0)
    effects = {i: v for i, v in enumerate(memory) if v != initial[i] and not 0x100 <= i < 0x200}
    assert effects
    return cpu.processorCycles, effects


def padding(directory, case, count):
    # Isolate SetWin's suffix fill between the conversion loop and DrawWinFrame.
    memory, listing = load(directory, case)
    block = listing.split("loc_SetWin_11:\n")[1].split("JSR.A proc_DrawWinFrame")[0]
    pc = int(re.search(r"; \$(\w+):", block)[1], 16)
    operand = re.search(r"LDA.A global_s +; \$\w+: AD (\w\w \w\w)", block)[1]
    pointer = int.from_bytes(bytes.fromhex(operand), "little")
    assert memory[pc] == 0xa5  # LDA i
    memory[memory[pc+1]] = 18 - count
    memory[pointer:pointer+2] = b"\xf0\x90"
    memory[0x90ef:0x9104] = b"\x55" * 21
    cpu = MPU(memory=memory, pc=pc)
    while memory[cpu.pc] != 0x20:
        cpu.step()
        assert cpu.processorCycles < 2000
    assert memory[0x90ef:0x9104] == b"\x55" * (19 - count) + bytes(count) + b"\x55\x55"
    return cpu.processorCycles


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O")
    _, control, optimized = sys.argv
    cases = [("plasma-cart", "PLASMA.BuildDLists")]
    for proc in ("BuildRowOffsets", "BuildShiftedBobs", "BuildDisplayLists"):
        cases.append(("bobs-standalone", "UNLIMITED_BOBS." + proc))
    for runtime in ("cart", "standalone"):
        cases.extend([("tn-" + runtime, "Init"), ("kalscope-" + runtime, "InitGr8")])
        for length in (0, 1, 2, 6, 18):
            print(runtime, "padding", length, padding(control, "tn-" + runtime, length),
                  padding(optimized, "tn-" + runtime, length))
    for case, proc in cases:
        before, first = procedure(control, case, proc)
        after, last = procedure(optimized, case, proc)
        assert first == last, (case, proc)
        print(case, proc, before, after)
