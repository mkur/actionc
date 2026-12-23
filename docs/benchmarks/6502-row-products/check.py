"""Check linked arithmetic and audit scratch reads on the standalone practice path."""
from collections import Counter
import csv
from pathlib import Path
import sys

from py65.devices.mpu6502 import MPU

CHANGED = {0x82, 0x83, 0x84, 0x86, 0x87}
WORD = {*range(0x82, 0x88), 0xC0, 0xC1, 0xC2, 0xC6, 0xC7, 0xD3}


def load(folder, runtime):
    image = folder / ("robot-" + runtime)
    labels = {p[2]: int(p[1], 16) for p in map(str.split, image.with_suffix(".lab").read_text().splitlines())
              if len(p) == 3 and p[0] == "00"}
    data = image.with_suffix(".xex").read_bytes()
    start = int.from_bytes(data[2:4], "little")
    last = int.from_bytes(data[4:6], "little")
    assert len(data) == last - start + 13
    ram = bytearray(65536)
    ram[start:last+1] = data[6:-6]
    return labels, ram


def word(ram, addr):
    return ram[addr] | (ram[addr+1] << 8)


class Observed:
    def __init__(self, data):
        self.data = data
        self.pending = {}
        self.reads = Counter()
        self.writes = set()
        self.pc = 0

    def __getitem__(self, a):
        if a == 0x14:
            self.data[a] = (self.data[a] + 1) & 255
        if a in self.pending:
            self.reads[self.pending[a], a, self.pc] += 1
        return self.data[a]

    def __setitem__(self, a, value):
        self.writes.add(a)
        self.pending.pop(a, None)
        self.data[a] = value


def observe(folder, actors):
    # Mark the output lanes on return. A write kills a mark, a read reports it.
    lab, ram = load(folder, "standalone")
    ram[0x11] = 255
    trace = Observed(ram)
    cpu = MPU(memory=trace, pc=lab["PROC_MAIN_MAIN"])
    # Match the VM's six cycles for absolute DEC. Retain py65's page penalties.
    cpu.cycletime = list(cpu.cycletime)
    assert cpu.cycletime[0xce] == 3
    cpu.cycletime[0xce] = 6
    support = lab["PROC_PLAY_SUPPORT"]
    entries = {lab["PROC_ACTIONC_MULTB"]: "byte", lab["PROC_SYSLIB_MULTI"]: "word"}
    calls = Counter()
    lanes_seen = set()
    active = None
    visits = Counter()
    vm_costs = Counter()
    record = False

    def resume():
        return word(ram, 0x101 + cpu.sp) + 1

    def run(stop):
        nonlocal active
        for _ in range(500000):
            trace.pc = cpu.pc
            if cpu.pc in entries:
                assert active is None
                trace.writes.clear()
                active = (entries[cpu.pc], resume())
            start_cycles = cpu.processorCycles
            cpu.step()
            if record:
                visits[trace.pc] += 1
                # The VM charges a taken branch but omits page penalties.
                extra = cpu.excycles
                if extra and cpu.disassemble[ram[trace.pc]][1] == "rel":
                    extra -= 1
                assert extra in (0, 1)
                vm_costs[trace.pc] += cpu.processorCycles - start_cycles - extra
            if active and active[1] == cpu.pc:
                kind, after = active
                if kind == "byte":
                    lanes = CHANGED
                elif support <= after < lab["PROC_PLAY_COVERED"]:
                    lanes = (trace.writes & WORD) | {0x84, 0x85}
                else:
                    lanes = set()
                if lanes:
                    calls[kind] += 1
                    for a in lanes:
                        trace.pending[a] = kind
                        lanes_seen.add((kind, a))
                active = None
            if cpu.pc == stop:
                return
        raise AssertionError((hex(cpu.pc), hex(stop)))

    run(lab["PROC_ROOM_INDEXMARKERS"])
    if actors:
        grid = word(ram, lab["GLOBAL_ROOM_CELLS"])
        for x in (14, 17, 20, 23):
            ram[grid + 440 + x] = 43
        ram[grid + 414:grid + 427] = bytes([8] * 13)
    sample = lab["PROC_MACHINE_SAMPLE"]
    run(sample)
    sp = cpu.sp
    before = calls.copy()
    frames = []
    total = 0
    peak = 0
    for _ in range(64):
        run(resume())
        ram[lab["GLOBAL_MACHINE_CONSOLE"]] = 7
        keys = lab["GLOBAL_MACHINE_KEYS"]
        ram[keys:keys+4] = bytes([8, 0, 0, 255])
        run(lab["PROC_PLAY_PLAYTICK"])
        start = cpu.processorCycles
        record = True
        run(sample)
        record = False
        assert cpu.sp == sp
        elapsed = cpu.processorCycles - start
        peak = max(peak, elapsed)
        total += elapsed
        grid = word(ram, lab["GLOBAL_ROOM_CELLS"])
        frames.append((ram[grid:grid+800], ram[0xa000:0xb000],
                       word(ram, lab["GLOBAL_PLAY_ROBOT"]), word(ram, lab["GLOBAL_PLAY_SCORE"]),
                       word(ram, lab["GLOBAL_ROOM_REMAINING"])))
    with (folder / f"visits-{str(actors).lower()}.csv").open() as f:
        baseline = {int(pc): (int(n), int(cost)) for pc, n, cost in csv.reader(f)}
    assert {pc: (n, vm_costs[pc]) for pc, n in visits.items()} == baseline, folder
    assert word(ram, lab["GLOBAL_PLAY_SCORE"]) == 80
    assert word(ram, lab["GLOBAL_PLAY_ROBOT"]) == 36
    assert ram[lab["GLOBAL_PLAY_TICK"]] == 64
    if folder.name == "control":
        assert before == {"byte": 120}
        assert calls-before == {"word": 128, "byte": 440 if actors else 392}
        assert {a for kind, a in lanes_seen if kind == "word"} == WORD - {0xc0, 0xc1, 0xc2}
        print(folder.parent.name, "actors", actors, "live marks at stop", len(trace.pending))
    assert not trace.reads, trace.reads
    return frames, total, peak


def crosscheck(roots):
    parent = roots[0].parent
    with (parent / "rows.csv").open() as f:
        cases = list(csv.DictReader(f))
    with (parent / "crosscheck.csv").open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["origin", "build", "enemies", "py65_total", "py65_peak"])
        for root in roots:
            expected = {}
            for case in cases:
                if case["origin"] != root.name:
                    continue
                count = int(case["enemies"])
                name = case["build"]
                frames, total, peak = observe(root / name, bool(count))
                if name == "control":
                    expected[count] = frames
                assert frames == expected[count], (name, count)
                writer.writerow([root.name, name, count, total, peak])


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable assertions")
    crosscheck([Path(path) for path in sys.argv[1:]])
