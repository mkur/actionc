"""Execute every changed window in each distinct MADS artifact."""

from collections import Counter

from inventory import Image, moved, plans, reference, save, work
from py65.devices.mpu6502 import MPU


def word(code, pc):
    return int.from_bytes(code[pc : pc + 2], "little")


def execute(im, edits, e, code, runs, v, change=False, base=0):
    c = im.code
    a, z = e.start, e.end
    start, stops = a, [z]
    cpu = MPU(memory=bytearray(65536))
    ram = cpu.memory
    ram[im.origin : im.origin + len(code)] = code
    cpu.a, cpu.x, cpu.y, cpu.sp = 0x57, 0x49, 0xE9, 0xF2
    cpu.p = 0x30 | (v & 0xC7)  # Binary arithmetic, varying C, Z, N and V.
    ignore, mask, mutate = "", 0, None
    address = None
    if e.form in ("carry", "zero", "X", "Y"):
        if e.form == "zero":
            b = next(b for b in im.blocks.values() if b["start"] == z and b["kind"] == "jump")
        else:
            b = next(b for b in im.blocks.values() if b["end"] == z and b["kind"] == "jump")
        u, p = b["start"], b["term"]
        q = u - 2
        stops = [im.target(p, "Word16"), im.target(q, "Relative8")]
        if c[q - 2 : q] in (b"\xc9\xff", b"\xc9\x01"):
            start = q - 2 - (p - u)
            assert c[start] in (0xA5, 0xAD)
            if change:
                assert c[q] == 0xB0 and v == 0
                mutate = u
        else:
            start = q  # Non-counter guard. Vary incoming carry directly.
        if c[u] == 0xE8:
            cpu.x = v
        else:
            address = int.from_bytes(c[u + 1 : p], "little")
            ram[address] = v
        if e.form in ("X", "Y"):
            ignore, mask = "A" + e.form, 1
        if e.form == "zero":
            mask = 1 | (0x82 if v == 0 else 0)
    elif e.form == "test":
        start = max(pc for pc in (a - 3, a - 2) if pc in im.lines)
        assert c[start] in (0xAD, 0xA5)
        address = int.from_bytes(c[start + 1 : a], "little")
        ram[address] = v
        stops = [im.target(a + 2, "Relative8"), z]
        mask = 0x83
    elif e.form == "step":
        if c[a] in (0xA5, 0xAD):
            address = int.from_bytes(c[a + 1 : z - 4], "little")
            ram[address] = v
        else:
            assert c[a] == 0x18
            cpu.a = v
        ignore, mask = "A", 0x41
    elif e.form == "run":
        start = runs[0].start - 6
        stops = [runs[-1].end + 6]
        assert c[start] == 0xAC and c[start + 3] == 0x99
        address = word(c, start + 4)
        ram[word(c, start + 1)] = v
        for n, edit in enumerate(runs):
            ram[word(c, edit.end + 1)] = 0x70 + n
        mask = 0x41
    else:
        assert e.form in ("both", "pair")
        src = word(c, a + 19)
        assert c[a + 18] == 0xB9 and c[a + 16] == 0xA4
        ram[src : src + 256] = bytes(i ^ 0x5A for i in range(256))
        address = base + ((v - 2) & 255)
        ram[0xAA:0xAC] = base.to_bytes(2, "little")
        ram[c[a + 1]] = v
        if change:
            assert e.form == "both"
            mutate = a + 2 if edits else a + 16
        ignore, mask = ("XY" if e.form == "both" else "Y"), 0xC3
    targets = [im.origin + moved(pc, edits) for pc in stops]
    cpu.pc = im.origin + moved(start, edits)
    for _ in range(40):
        if cpu.pc in targets:
            break
        if mutate is not None and cpu.pc == im.origin + moved(mutate, edits):
            if base:
                ram[c[a + 1]] ^= 0x80
            else:
                ram[address] = 0xFF
            mutate = None
        cpu.step()
    assert mutate is None and cpu.pc in targets
    edge = targets.index(cpu.pc)
    if base:
        assert ram[address] == v ^ 0x5A ^ (0x80 if change else 0)
        ram[0xAA:0xAC] = b"\0\0"  # dead compiler scratch
    if e.form == "step":
        assert cpu.y == (v + c[z - 2] * (1 if c[z - 3] == 0x69 else -1)) & 255
    if e.form == "run":
        assert cpu.y == (v + 4) & 255
        assert [ram[address + ((v + i) & 255)] for i in range(5)] == [0x57, 0x70, 0x71, 0x72, 0x73]
    if e.form == "carry" and change:
        assert edge == 0 and ram[address] == 0
    regs = [value for key, value in zip("AXY", (cpu.a, cpu.x, cpu.y)) if key not in ignore]
    # Compare the affected application memory and all required register outputs.
    result = (edge, regs, cpu.sp, cpu.p & ~mask)
    if e.form == "run":
        return result + (ram[address : address + 256],), cpu.processorCycles
    return result + (ram[address] if address is not None else None,), cpu.processorCycles


def check(im, mode, edits):
    code = (work / mode / (im.case + ".xex")).read_bytes()[6:-6]
    runs = [e for e in edits if e.form == "run"]
    for e in edits:
        if e.form == "run" and e != runs[0]:
            continue
        tests = [(False, 0, range(256))]
        if e.form in ("pair", "both"):
            tests = [
                (change, base, range(256))
                for base in (0x7100, 0x71FD, 0x70FF)
                for change in ([False, True] if e.form == "both" else [False])
            ]
        elif e.form == "carry":
            b = next(b for b in im.blocks.values() if b["term"] == e.start)
            if im.code[b["start"] - 4 : b["start"] - 2] == b"\xc9\xff":
                tests.append((True, 0, [0]))
        counts = Counter()
        for change, base, values in tests:
            for v in values:
                before, old = execute(im, (), e, im.code, runs, v, change, base)
                after, new = execute(im, edits, e, code, runs, v, change, base)
                assert before == after, (im.case, mode, e, v, before, after)
                counts[before[0], change, new - old] += 1
        for (edge, changed, delta), n in sorted(counts.items()):
            yield [im.case, mode, im.pc(e.start), e.form, edge, int(changed), delta, n]


if __name__ == "__main__":
    rows = []
    for case in reference:
        im = Image(case)
        seen = {()}
        for mode, edits in plans(im).items():
            if edits not in seen:
                rows.extend(check(im, mode, edits))
                seen.add(edits)
    save("cpu.csv", "case mode start form edge intervening_change cycles_delta pairs", rows)
    print(sum(r[-1] for r in rows), "paired executions")
