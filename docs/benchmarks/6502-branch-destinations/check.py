"""Cross-check local selection and execute both paths in every distinct linked variant."""
from collections import Counter, defaultdict
import csv
from itertools import product
from py65.devices.mpu6502 import MPU
from sites import Image, fits, modes, moved, reference, save, work
from link import opcodes


def optimum(im, owner):
    # Independent exhaustive bound per routine. Only remove one JMP per
    # conditional. Give each source credit for all possible intervening cuts.
    local = [s for s in im.sources if s.jump.owner == owner and s.kind != "stub" and im.clear(s)]
    all_cuts = {s.jump.pc for s in local}
    choices = defaultdict(lambda: [None])
    for s in local:
        opts = [q.pc for q in im.jumps.values() if q.owner == owner and q.key == s.jump.key
                and q.target == s.jump.target and q.pc != s.jump.pc and q.pc not in im.protected]
        assert not fits(s.pc, s.jump.target, all_cuts)
        if any(fits(s.pc, q, all_cuts - {q}) for q in opts):
            choices[s.pc].append((s, opts))
    best = 0
    for assignment in product(*choices.values()):
        cuts = {s.jump.pc for s, _ in filter(None, assignment)}
        if len(cuts) <= best:
            continue
        if all(any(q not in cuts and fits(s.pc, q, cuts) for q in opts)
               for s, opts in filter(None, assignment)):
            best = len(cuts)
    return best


def cpu(data):
    ram = bytearray(65536)
    start = int.from_bytes(data[2:4], "little")
    ram[start:start+len(data)-12] = data[6:-6]
    return MPU(memory=ram)


def transfer(m, pc, status, jumps):
    m.pc, m.p, m.a, m.x, m.y, m.sp = pc, status, 0x92, 0x5b, 0xce, 1
    m.processorCycles = 0
    assert m.memory[pc] in opcodes
    m.step()
    via = m.pc if m.pc in jumps else None
    if via is not None:
        assert m.memory[via] == 0x4c
        m.step()
    assert (m.p, m.a, m.x, m.y, m.sp) == (status, 0x92, 0x5b, 0xce, 1)
    return m.pc, via, m.processorCycles


def check(im, mode, plan, data):
    old, new = cpu(im.xex), cpu(data)
    cuts = {s.jump.pc for s, _ in plan.values()}
    def addr(offset):
        return im.origin + moved(offset, cuts)
    for p, (s, to) in sorted(plan.items()):
        direct = to == s.jump.target
        double = s.kind in ("first", "second")
        before = {p+2, p+5} if double else {p+2}
        after = {addr(p)+2} if double else set()
        if not direct:
            after.add(addr(to))
        diff = {}
        for flags in range(64):
            status = 0x30 | (flags & 15) | ((flags & 48) << 2)
            target, via, a = transfer(old, im.origin+p, status, {im.origin+x for x in before})
            result, relay, b = transfer(new, addr(p), status, after)
            assert result == addr(target-im.origin), (im.case, mode, hex(p), status)
            taken = via == im.origin+s.jump.pc
            if taken:
                assert target == im.origin + s.jump.target
                assert relay == (None if direct else addr(to))
            assert diff.setdefault(taken, b-a) == b-a
        assert set(diff) == {True, False}
        r = im.blocks[s.jump.owner, s.block]
        if mode in ("simple", "local"):
            assert im.jumps[to].kind != "outline"
            assert im.jumps[to].key == s.jump.key and to not in im.entries
        runs.append([im.case, mode, r["name"], s.block, s.kind, int(r["asm"]),
                     f"{im.origin+p:04X}", opcodes[im.code[p]], f"{im.origin+s.jump.pc:04X}",
                     f"{im.origin+s.jump.target:04X}", "" if direct else f"{im.origin+to:04X}",
                     "direct" if direct else im.jumps[to].kind,
                     f"{addr(p):04X}", opcodes[new.memory[addr(p)]],
                     f"{addr(to):04X}", addr(to)-addr(p)-2, diff[True], diff[False]])


def summarize(im):
    totals = Counter()
    plans = {m: im.select(m) for m in modes}
    local = plans["local"]
    for s in im.sources:
        if s.kind == "stub":
            continue
        totals[s.kind] += 1
        if not im.clear(s):
            continue
        options = im.options(s, {s.jump.pc})
        if options:
            totals["eligible_"+s.kind] += 1
            assert not any(a.pc in im.entries for a in options)
    assert sum(optimum(im, r) for r in {s.jump.owner for s in im.sources}) == len(local)
    for p, (s, d) in local.items():
        totals[im.jumps[d].kind] += 1
    summary.append([im.case, len(im.xex), totals["single"], totals["eligible_single"],
                    totals["first"], totals["jump"], totals["arm"],
                    *[3*len(plan) for plan in plans.values()]])
    with (work / "trials.csv").open() as stream:
        for row in csv.DictReader(stream):
            if row["case"] == im.case and row["mode"] == row["artifact"] != "base":
                mode = row["mode"]
                check(im, mode, plans[mode], (work / mode / (im.case+".xex")).read_bytes())


# Displacement is relative to the byte after the opcode and operand.
assert not fits(500,373,set()) and fits(500,374,set())
assert fits(500,629,set()) and not fits(500,630,set())
assert fits(500,632,{502}) and not fits(500,633,{502})
summary, runs = [], []
for case in sorted(reference):
    summarize(Image(case))
save("images.csv", "case bytes five eligible_five eight use_jump use_arm simple local shared combined", summary)
save("sites.csv", "case artifact routine block kind has_asm old_pc old_op deleted target kept anchor new_pc new_op branch_to displacement delta_via_deleted delta_other", runs)
print(len(runs), "distinct artifact sites,", 64*len(runs), "paired executions")
