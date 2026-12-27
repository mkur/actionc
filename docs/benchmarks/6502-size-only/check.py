"""Cross-check every compare elimination against the linked instructions and branch targets."""

import csv
import re
import sys
from pathlib import Path

from py65.devices.mpu6502 import MPU

work = Path(sys.argv[1]).resolve()


def artifact(stem):
    data = stem.with_suffix(".xex").read_bytes()
    text = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    start = int.from_bytes(data[2:4], "little")
    ram = bytearray(65536)
    ram[start : start + len(data) - 12] = data[6:-6]
    return text, MPU(memory=ram)


def tests(text):
    # Match the direct operand and the linked target label. Ignore any
    # differences in unrelated loops whose physical block order changed.
    pattern = (
        r"^        (LDA\.[AZ] \S+) +; \$([0-9A-F]{4}): .*\n"
        r"(        CMP #\$01 +; .*\n)?"
        r"        (BCC|BCS|BEQ|BNE) (\S+) +; \$([0-9A-F]{4}): "
    )
    for m in re.finditer(pattern, text, re.MULTILINE):
        yield (m[1], m[5]), bool(m[3]), m[4], int(m[2], 16), int(m[6], 16)


def step(cpu, pc, end, op, value):
    cpu.pc = pc
    cpu.p = 0x75
    cpu.processorCycles = 0
    data = cpu.memory
    n = {0xA5: 1, 0xAD: 2}[data[pc]]
    addr = int.from_bytes(data[pc + 1 : pc + 1 + n], "little")
    data[addr] = value
    cpu.step()
    if cpu.pc != end:
        assert data[cpu.pc : cpu.pc + 2] == b"\xc9\x01"
        cpu.step()
    assert cpu.pc == end and data[end] == {"BCC": 0x90, "BCS": 0xB0, "BEQ": 0xF0, "BNE": 0xD0}[op]
    cpu.step()
    assert cpu.a == value and cpu.p & 0x7C == 0x74
    return cpu.pc != end + 2, cpu.processorCycles


def check(goal, case):
    baseline = work / "stock" / goal / case
    changed = work / "compare" / goal / case
    a, old = artifact(baseline)
    b, new = artifact(changed)
    delta = baseline.with_suffix(".xex").stat().st_size - changed.with_suffix(".xex").stat().st_size
    rows = []
    for key, cmp1, op, pc, end in tests(a):
        if not cmp1 or op not in ("BCC", "BCS"):
            continue
        replacement = {"BCC": "BEQ", "BCS": "BNE"}[op]
        matches = [(p, q) for k, c, o, p, q in tests(b) if k == key and not c and o == replacement]
        if not matches:
            continue
        [(p, q)] = matches
        costs = {}
        for value in range(256):
            taken, before = step(old, pc, end, op, value)
            result, after = step(new, p, q, replacement, value)
            assert result == taken == (value == 0 if op == "BCC" else value != 0)
            assert costs.setdefault(taken, before - after) == before - after and before > after
        rows.append(
            [
                goal,
                case,
                key[0],
                key[1],
                f"{pc:04X}",
                f"{p:04X}",
                op,
                replacement,
                costs[False],
                costs[True],
            ]
        )
    assert len(rows) == a.count("CMP #$01") - b.count("CMP #$01") and delta == 2 * len(rows), (
        goal,
        case,
        len(rows),
        delta,
    )
    return rows


if __name__ == "__main__":
    assert __debug__
    with (work / "comparisons.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(
            [
                "goal",
                "case",
                "load",
                "target",
                "before",
                "after",
                "old",
                "new",
                "fallthrough_saved",
                "taken_saved",
            ]
        )
        for g in ("O2", "O3"):
            files = sorted((work / "compare" / g).glob("*.xex"))
            assert len(files) == 62
            for file in files:
                writer.writerows(check(g, file.stem))
