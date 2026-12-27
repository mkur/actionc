"""Check the Bobs startup tables against independent formulas at the measured entries."""
import json
from pathlib import Path
import sys

from py65.devices.mpu6502 import MPU
from matrix import cases, read


def word(value):
    return value.to_bytes(2, "little")


def shifted(source, padding):
    # Shift the entire 48-byte strip by 0, 2, 4 and 6 bits with a transparent edge.
    strip = int.from_bytes(bytes([padding]) + source, "big")
    mask = (1 << 384) - 1
    return b"".join(((strip >> bits) & mask).to_bytes(48, "big") + bytes([padding]) * 16
                    for bits in (0, 2, 4, 6))


def display_list(i, status):
    base = 0x1010 + i * 0x2000
    return (b"\x70" * 3 + b"\x4e" + word(base) + b"\x0e" * 101
            + b"\x4e" + word(base + 4080) + b"\x0e" * 88 + b"\x8e"
            + b"\x42" + word(status) + b"\x41" + word(0x7000 + i * 1024))


def check(work, row):
    stem = work / row["goal"] / row["case"]
    obj = stem.with_suffix(".xex").read_bytes()
    symbols = json.loads(stem.with_suffix(".json").read_text())["symbols"]

    def address(name):
        symbol, = [s for s in symbols if s["scope"] == "Global"
                   and s["name"].startswith(f"M_UNLIMITED_BOBS_{name}_")]
        return symbol["address"]

    ram = bytearray(65536)
    assert obj[2:4] == word(0x8000)
    ram[0x8000:0x8000 + len(obj) - 12] = obj[6:-6]
    ram[0x1FE:0x200] = word(0x05FF)
    ram[0x69:0x6B] = word(0xA000)
    if row["procedure"].endswith(".BuildRowOffsets"):
        outputs = {address("ROWOFFSETS"): b"".join(word(40 * y) for y in range(192))}
    elif row["procedure"].endswith(".BuildShiftedBobs"):
        outputs = {}
        for source, dest, fill in (("BOBMASK", "SHIFTEDMASKS", 255), ("BOBPIXELS", "SHIFTEDPIXELS", 0)):
            p = address(source)
            outputs[address(dest)] = shifted(ram[p:p + 48], fill)
    else:
        assert row["procedure"].endswith(".BuildDisplayLists")
        outputs = {0x7000 + i * 1024: display_list(i, address("STATUS")) for i in range(3)}
    cpu = MPU(memory=ram, pc=int(row["start"][1:], 16))
    cpu.sp = 253
    cycles = int(row["cycles"])
    while cpu.pc != 0x600:
        assert cpu.processorCycles < cycles
        cpu.step()
    assert cpu.sp == 255 and cpu.processorCycles == cycles
    for start, expected in outputs.items():
        assert ram[start:start + len(expected)] == expected, (stem, row["procedure"], start)


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    cases(work)
    rows = [r for r in read(work / "cycles.csv") if r["case"] == "bobs-standalone"]
    assert len(rows) == 9
    for goal in ("O2", "Os", "O3"):
        paths = [row for row in rows if row["goal"] == goal]
        assert len({row["procedure"] for row in paths}) == 3
        for row in paths:
            check(work, row)
        print(goal, "Bobs startup checks passed")
