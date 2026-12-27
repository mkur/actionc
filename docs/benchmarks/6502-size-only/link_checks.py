"""Reassemble the changed goal trials. Check local timing of their additional transfers."""

import re
import sys

from check import artifact, work
from report import crosses, write

sys.path.insert(0, "docs/benchmarks/6502-branch-destinations")
from link import assemble


def step(cpu, pc, flags, jumps):
    cpu.pc = pc
    cpu.p = flags
    cpu.processorCycles = 0
    cpu.step()
    if cpu.pc in jumps:
        assert cpu.memory[cpu.pc] == 0x4C
        cpu.step()
    assert cpu.p == flags
    return cpu.pc, cpu.processorCycles


def relative(text, cpu):
    """Include ordinary relative instructions printed in the MADS listing."""
    for pc in re.findall(
        r"^        B(?:CC|CS|NE|EQ|PL|MI|VC|VS) .*?; \$([\dA-F]{4}): ", text, re.MULTILINE
    ):
        address = int(pc, 16)
        assert cpu.memory[address] & 31 == 16
        offset = int.from_bytes(cpu.memory[address + 1 : address + 2], "little", signed=True)
        yield address, address + 2 + offset


def check_transfers(stem):
    case = stem.name
    before, a = artifact(work / "compare" / stem.parent.name / case)
    after, b = artifact(stem)
    branches = [
        row.split()[2:]
        for row in stem.with_suffix(".log").read_text().splitlines()
        if row.startswith("audit branch ")
    ]
    cuts = [(int(d[-4]) + 2, 1) if d[0] == "Carry" else (int(d[-4]) + 5, 3) for d in branches]

    def slide(pc):
        return pc - sum(n for pos, n in cuts if pos < pc)

    for k, _, _, *addr in branches:
        old, oldto, pc, to = map(int, addr)
        assert slide(old) == pc
        if k == "Carry":
            assert a.memory[old] == 0x4C and b.memory[pc] in (0x90, 0xB0)
            assert slide(oldto) == to and (pc + 2) // 256 == to // 256
            flags = 0x70 + int(b.memory[pc] == 0xB0)
            assert step(a, old, flags, set()) == (oldto, 3) and step(b, pc, flags, set()) == (to, 3)
        else:
            assert k == "Second" and a.memory[old] == b.memory[pc]
            assert oldto == old + 5 and a.memory[old + 1] == 3
            # Same branch sense. Both paths still execute one absolute JMP.
            for f in range(64):
                flags = 0x30 | (f & 15) | ((f & 48) << 2)
                dest, cycles = step(a, old, flags, {old + 2, old + 5})
                new, actual = step(b, pc, flags, {pc + 2, to})
                assert new == slide(dest)
                expected = (
                    0
                    if cycles == 5
                    else int((pc + 2) // 256 != to // 256) - int((old + 2) // 256 != oldto // 256)
                )
                assert actual - cycles == expected

    changed = {int(d[-4]) for d in branches}
    linked = dict(relative(after, b))
    for old, dest in relative(before, a):
        if old in changed:
            continue
        pc, target = slide(old), slide(dest)
        assert linked[pc] == target and a.memory[old] == b.memory[pc]
        delta = crosses(pc, target) - crosses(old, dest)
        if delta:
            yield [
                stem.parent.name,
                stem.parent.parent.name,
                case,
                *[f"{v:04X}" for v in (old, dest, pc, target)],
                delta,
            ]


if __name__ == "__main__":
    assert __debug__
    count = 0
    pages = []
    for goal in ("O2", "O3"):
        for mode in ("compare", "same-page", "second"):
            control = "stock" if mode == "compare" else "compare"
            trials = sorted((work / mode / goal).glob("*.xex"))
            assert len(trials) == 62
            for file in trials:
                data = file.read_bytes()
                if data == (work / control / goal / file.name).read_bytes():
                    continue
                count += 1
                source = file.with_suffix(".asm").read_text().replace("\r\n", "\n")
                for nl in ("\n", "\r\n"):
                    xex, _ = assemble(work / "trial", source, nl)
                    assert xex == data, file
                if mode != "compare":
                    pages.extend(check_transfers(file.with_suffix("")))
    write("pages.csv", "goal mode case old_pc old_target pc target taken_delta", pages)
    print("Reassembled and checked", count, "changed images")
