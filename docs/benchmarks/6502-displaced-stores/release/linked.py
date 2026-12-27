"""Linked store checks for release builds. MADS supplies relocated labels."""

import sys
from pathlib import Path

from py65.devices.mpu6502 import MPU

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from path import run


def real(base, labels):
    # Supply a controlled FASC result, including a zero-prefixed mantissa.
    for source in (b"000123.45", b"01", b"-3.1", b"0000.001"):
        for dest in (0x6000, 0x60FE):
            ram = base.copy()
            ram[0x600:0x603] = b"\x20" + labels["PROC_STRR"].to_bytes(2, "little")
            ram[dest - 1 : dest + 18] = b"\xa5" * 19
            ram[0xA3] = dest >> 8
            cpu = MPU(memory=ram)
            cpu.a, cpu.x, cpu.y = 0, 0x62, dest & 255
            run(cpu, 0x600, 0xD8E6)
            ram[0xD8E6] = 0x60
            ram[0xF3:0xF5] = b"\xfc\x62"
            ram[0x62FC : 0x62FC + len(source)] = source
            ram[0x62FB + len(source)] |= 128
            run(cpu, 0xD8E6, 0x603)
            value = source.lstrip(b"0")
            assert ram[dest - 1 : dest + 18] == (
                bytes([0xA5, len(value)]) + value + b"\xa5" * (17 - len(value))
            )


def qr(base, labels):
    # Begin immediately after Graphics, at the volatile word input.
    check = labels["LOC_BENCH_QR_1D_RUN_1"]
    start = base.index(b"\xa5\x58", labels["PROC_BENCH_QR_1D_RUN"], check)
    qr = labels["GLOBAL_BENCH_QR_1D_QR"]
    for screen in (0x6000, 0x60F7):
        ram = base.copy()
        ram[0x58:0x5A] = screen.to_bytes(2, "little")
        expected = bytearray([0xA5] * 352)
        ram[screen - 1 : screen + 351] = expected
        for i in range(175):
            expected[1 + i + 5 * (i // 5)] = ram[qr + i]
        cpu = MPU(memory=ram)
        run(cpu, start, check)
        for _ in range(10000):
            cpu.step()
            if cpu.pc == check:
                break
        assert cpu.pc == check
        assert ram[screen - 1 : screen + 351] == expected
        assert ram[0xE2] == 175
        assert int.from_bytes(ram[0xE0:0xE2], "little") == screen + 175


def step_window(code, origin, edit, changed, value, dest, mutate):
    """Check all ordinary data reads and writes independently of dead flags."""

    class Observed(bytearray):
        def __getitem__(self, address):
            if isinstance(address, int) and address in watch:
                events.append(("read", address))
            return super().__getitem__(address)

        def __setitem__(self, address, v):
            if isinstance(address, int) and address in watch:
                events.append(("write", address))
            return super().__setitem__(address, v)

    events, watch = [], set()
    ram = Observed(65536)
    ram[origin : origin + len(code)] = code
    start, stop = origin + edit.start, origin + edit.end - changed * edit.saved
    cpu = MPU(memory=ram, pc=start)
    cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p = value, 0x71, 0x49, 0xF5, 0x67
    target = dest + value
    expected_events = []
    second = None
    if edit.form == "mask":
        ram[0xAC:0xAE] = dest.to_bytes(2, "little")
        assert ram[start - 3] == 0x20
        load = start + (1 if changed else 11)
        assert ram[load] == 0xAD
        scalar = int.from_bytes(ram[load + 1 : load + 3], "little")
        ram[scalar] = value ^ 0x59
        result = (value ^ 0x59) & 127
        expected_events.append(("read", scalar))
    else:
        ram[0xAA:0xAC] = dest.to_bytes(2, "little")
        index = ram[start + 1]
        ram[index] = value
        steps = 2 if edit.form == "count_both" else 0
        load = stop - (5 if changed else 7)
        assert ram[load] == (0xBD if changed else 0xB9)
        table = int.from_bytes(ram[load + 1 : load + 3], "little")
        ram[table : table + 256] = bytes(x ^ 0x5A for x in range(256))
        slot = ((value ^ (128 if mutate else 0)) + steps) & 255
        result = slot ^ 0x5A
        if mutate:
            second = start + (2 if changed else 13)
        expected_events.extend([("read", index)] * 2 + [("read", table + slot)])
    expected_events.append(("write", target))
    watch.update(a for _, a in expected_events)
    wanted = bytearray(ram)
    wanted[target] = result
    for _ in range(32):
        if cpu.pc == stop:
            break
        if cpu.pc == second:
            wanted[index] ^= 128
            bytearray.__setitem__(ram, index, wanted[index])
            second = None
        cpu.step()
    assert events == expected_events and cpu.pc == stop and second is None
    assert cpu.a == result and cpu.sp == 0xF5 and cpu.p & 0x3C == 0x24
    if edit.form == "mask":
        assert cpu.x == 0x71
    ram[0xAA:0xAE] = wanted[0xAA:0xAE]
    assert ram == wanted
    return cpu.processorCycles


def sieve(code, origin, start, stop, cart, index):
    """Run the reordered inner loop from entry through its outer jump."""
    ram = bytearray(65536)
    ram[origin : origin + len(code)] = code
    ram[0x8000:0xA000] = bytes([1]) * 0x2000
    ram[0xE0:0xE8] = bytes([0xFF]) * 8
    pos = 0xE2 if cart else 0xE4
    ram[pos : pos + 2] = index.to_bytes(2, "little")
    if cart:
        ram[0xE0] = 17
    else:
        ram[0xE6:0xE8] = (17).to_bytes(2, "little")
    cpu = MPU(memory=ram)
    run(cpu, start, stop)
    marked = range(index, 8192, 17)
    assert [i for i, v in enumerate(ram[0x8000:0xA000]) if v == 0] == list(marked)
    assert int.from_bytes(ram[pos : pos + 2], "little") == index + 17 * len(marked)
    return (
        ram[:256],
        ram[0x8000:0xA000],
        cpu.a,
        cpu.x,
        cpu.y,
        cpu.p,
        cpu.sp,
    ), cpu.processorCycles
