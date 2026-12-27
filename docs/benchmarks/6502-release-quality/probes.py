"""Fresh direct calls on the matrix images. Reuse the pinned bounded workload oracles."""
from collections import Counter
from pathlib import Path
import re
from struct import pack, unpack_from
import sys
from unittest.mock import patch

from matrix import BENCH, GOALS, HERE, cases, read, write

sys.path.insert(0, str(BENCH / "6502-loop-alignment"))
sys.path.insert(0, str(BENCH / "6502-codegen-refresh"))
import calls
import measure


def directory(stem, expected):
    listing = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    proc = "FormatDirectoryRow"
    (lo, hi), = [(a, b) for a, b, name in measure.procedures(listing) if name == proc]
    visits = Counter()

    class CounterMPU(measure.MPU):
        def step(self):
            visits[self.pc] += 1
            return super().step()

    with patch.object(measure, "MPU", CounterMPU):
        cycles, _ = measure.run(stem.with_suffix(".xex").read_bytes(), proc, lo, hi, listing)
    assert cycles == int(expected["cycles"])
    helper = [a for a, _, name in measure.procedures(listing) if name == "ACTIONC.OUTLINE.Copy"]
    hits = visits[helper[0]] if helper else 0
    return cycles, hits


def allocate(folder, case):
    # Same sentinel and two-block walk as the word_load_sharing allocator test.
    text = (folder / (case + ".asm")).read_text()
    addr = int(re.search(r"^; ===== DATA FreeList \$(\w+)", text, re.M)[1], 16)

    def fresh(ram):
        ram[addr:addr + 2] = pack("<H", 0x6000)
        ram[0x6000:0x6004] = pack("<HH", 0, 0x7000)
        ram[0x7000:0x7004] = pack("<HH", 255, 0x7400)
        ram[0x7400:0x7404] = pack("<HH", 264, 0)

    ram, cpu, _ = calls.call(folder, case, "Alloc", pack("<HH", 256, 0), fresh)
    assert unpack_from("<H", ram, 0xa0) == (0x7408,)
    assert unpack_from("<HH", ram, 0x7000) == (255, 0x7400)
    assert unpack_from("<HH", ram, 0x7400) == (8, 0)
    yield "Alloc", "walk and split", cpu.processorCycles

    def adjacent(ram):
        fresh(ram)
        ram[0x7000:0x7004] = pack("<HH", 32, 0x7030)
        ram[0x7030:0x7034] = pack("<HH", 32, 0)

    ram, cpu, _ = calls.call(folder, case, "Free", pack("<HH", 0x7020, 16), adjacent)
    assert unpack_from("<HH", ram, 0x7000) == (48, 0x7030)
    assert unpack_from("<HH", ram, 0x7030) == (32, 0)
    yield "Free", "both neighbours", cpu.processorCycles


def main(work):
    cases(work)
    prior = {(r["case"], r["goal"]): r for r in read(HERE / "cycles.csv")
             if r["procedure"] == "FormatDirectoryRow"}
    rows = []
    for goal in GOALS:
        folder = work / goal
        for rt in ("cart", "standalone"):
            def add(name, proc, workload, cycles, hits=""):
                rows.append(dict(case=name + "-" + rt, goal=goal, procedure=proc,
                                 workload=workload, cycles=cycles, outline_visits=hits))
            for name in ("tn", "tndbg"):
                case = name + "-" + rt
                cycles, hits = directory(folder / case, prior[case, goal])
                add(name, "FormatDirectoryRow", "18-byte row", cycles, hits)
            for name, proc in (("boing", "BOING.Blit"), ("lander", "LANDER.BlitXor")):
                _, _, size, aligned, crossing = calls.blit(folder, name + "-" + rt)
                assert size == 58
                add(name, proc, "aligned", aligned)
                add(name, proc, "crossing", crossing)
            for proc, workload, cycles in allocate(folder, "allocate-" + rt):
                add("allocate", proc, workload, cycles)
    write(work / "probes.csv", rows)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
