"""Execute the linked Convert and Handle copy, including the eight-byte boundary."""

import os
import re
import subprocess
import sys
from hashlib import sha256

from py65.devices.mpu6502 import MPU

sys.path.insert(0, "docs/benchmarks/6502-branch-destinations")
from link import assemble
from sites import save, work


def run(cpu, start, stop):
    cpu.pc = start
    for _ in range(3000):
        if cpu.pc == stop:
            return
        cpu.step()
    raise AssertionError((hex(cpu.pc), hex(stop)))


def word(ram, addr):
    return int.from_bytes(ram[addr : addr + 2], "little")


def test(case, mode):
    stem = work / mode / case
    text = stem.with_suffix(".asm").read_text()
    data, labels = assemble(work / "path-check", text, "\n")
    assert data == stem.with_suffix(".xex").read_bytes()
    origin = int.from_bytes(data[2:4], "little")
    base = bytearray(65536)
    base[origin : origin + len(data) - 12] = data[6:-6]
    convert, fname = labels["PROC_CONVERT"], labels["GLOBAL_FNAME"]
    (start,) = [
        i - 6
        for i in range(labels["PROC_HANDLE"], origin + len(data) - 15)
        if base[i - 2 : i + 3]
        == b"\xa0\x2e\x20" + labels["PROC_INSTR"].to_bytes(2, "little")
    ]
    assert base[start : start + 4] == bytes([0xA9, fname & 255, 0xA2, fname >> 8])
    stop = base.index(b"\x20" + labels["PROC_XIO"].to_bytes(2, "little"), start)
    assert base[stop - 4 : stop] == b"\xa2\x29\xa0\x00"
    for panel in ("LP", "RP"):
        table = word(base, labels["LOCAL_SETWIN_" + panel + "_NAMES"])
        path = labels["LOCAL_SETWIN_" + panel + "_PATHBUF"]
        adjacent = "RP_PATHBUF" if panel == "LP" else "LP_DIRBUF"
        assert path + 47 == labels["LOCAL_SETWIN_" + adjacent]
        for depth in range(1, 5):
            slot = word(base, table + depth * 2)
            assert slot == path + 11 + (depth - 1) * 9
            for n in range(9):
                for ext in (b"", b"XYZ"):
                    ram = base.copy()
                    cpu = MPU(memory=ram)
                    # Full screen row with a space-padded base and blank extension.
                    row = 0x7800
                    letters = bytes(range(0x21, 0x21 + n))
                    ram[row + 2 : row + 2 + n] = letters
                    ram[row + 11 : row + 11 + len(ext)] = bytes(c - 32 for c in ext)
                    ram[0x600:0x603] = b"\x20" + convert.to_bytes(2, "little")
                    cpu.a, cpu.x = row & 255, row >> 8
                    run(cpu, 0x600, 0x603)
                    name = bytes(c + 32 for c in letters)
                    assert (
                        ram[fname : fname + 4 + n + len(ext)]
                        == bytes([3 + n + len(ext)]) + b"D:" + name + b"." + ext
                    )
                    ptr = labels["GLOBAL_DIRNAMES"]
                    ram[ptr : ptr + 2] = table.to_bytes(2, "little")
                    ram[labels["GLOBAL_ACTIVE"] + 1] = depth
                    ram[path - 1 : path + 48] = bytes([0xA5]) * 49
                    stack = cpu.sp
                    cycles = cpu.processorCycles
                    run(cpu, start, stop)
                    assert cpu.sp == stack and word(ram, labels["GLOBAL_S"]) == slot
                    expected = bytes([n]) + name
                    assert ram[slot : slot + n + 1] == expected
                    assert (
                        ram[fname : fname + 4 + n + len(ext)]
                        == bytes([3 + n + len(ext)]) + b"D:" + name + b"." + ext
                    )
                    assert (cpu.a, cpu.x, cpu.y, word(ram, 0xA4)) == (1, 41, 0, fname)
                    assert ram[path - 1 : slot] == bytes([0xA5]) * (slot - path + 1)
                    extra = ram[slot + n + 1 : path + 48]
                    dot = extra[0] == 46
                    assert extra[int(dot) :] == bytes([0xA5]) * (len(extra) - int(dot))
                    assert dot == (mode in ("images", "both", "pair"))
                    if n == 8 and not ext:
                        yield [
                            case,
                            mode,
                            panel,
                            depth,
                            f"{slot:04X}",
                            f"{slot + 9:04X}",
                            adjacent if depth == 4 else "next_length",
                            f"{ram[slot + 9]:02X}",
                            cpu.processorCycles - cycles,
                            ram[0xE0],
                            ram[0xE1],
                        ]


def workload(case, mode):
    stem = work / mode / case
    log = stem.with_suffix(".log")
    if mode not in ("both", "pair", "bound_both", "bound_pair", "count_both"):
        with log.open("wb") as stream:
            subprocess.run(
                [work / "runner", stem],
                stdout=stream,
                stderr=stream,
                check=True,
                env={**os.environ, "ACTIONC_TN_HOME_CYCLES": "1"},
            )
    values = re.findall(r"(?:64 files|peak stack|SwapWin|Copy) (\d+)", log.read_text())
    assert len(values) == 6 and values[2] == values[3]
    return values[:3] + values[4:]


if __name__ == "__main__":
    rows = []
    summaries = []
    for mode in (
        "images",
        "bound",
        "direct",
        "length",
        "move",
        "named",
        "namedmove",
        "count",
        "compact",
        "both",
        "pair",
        "bound_both",
        "bound_pair",
        "count_both",
    ):
        for case in ["tn-cart", "tn-standalone", "tndbg-cart", "tndbg-standalone"]:
            metrics = workload(case, mode)
            checks = list(test(case, mode))
            assert len(checks) == 8
            rows.extend(checks)
            data = (work / mode / (case + ".xex")).read_bytes()
            baseline = (work / "images" / (case + ".xex")).stat().st_size
            cycles = [r[8] for r in checks]
            summaries.append(
                [
                    case,
                    mode,
                    len(data),
                    len(data) - baseline,
                    min(cycles),
                    max(cycles),
                    *metrics,
                    sha256(data).hexdigest(),
                ]
            )
            print(case, mode, checks[-1], flush=True)
    save(
        "path.csv", "case mode panel depth slot following owner value cycles i j", rows
    )
    save(
        "tn.csv",
        "case mode bytes delta copy_min copy_max init peak swap copy_small copy_large sha256",
        summaries,
    )
