"""Compare complete PLAY routine paths in paired release listings and XEX files."""

from collections import Counter
import csv
from itertools import product
from pathlib import Path
import re
import struct
import sys

from py65.devices.mpu6502 import MPU


def cases(name):
    if name == "TryClimb":
        return product(range(4), *[[0, 22, 23]] * 3)
    if name == "Walk":
        # Neutral, left and right on a portal, with fire newly pressed.
        return ((stick, 11, 0, 0) for stick in (0, 4, 8))
    if name == "Jump":
        inputs = range(32)
    elif name == "Travel":
        # The game replays exercise the arrival and pad-selection paths.
        inputs = (n for n in range(2, 117) if n != 61)
    else:
        inputs = range(256)
    return ((value, 0, 0, 0) for value in inputs)


def samples(stem):
    listing = stem.with_suffix(".asm").read_text()
    data = stem.with_suffix(".xex").read_bytes()
    start, last = struct.unpack_from("<HH", data, 2)
    initial = [0] * 65536
    initial[start:last + 1] = data[6:6 + last - start + 1]

    def address(symbol):
        # Record and type labels can share the same DATA heading.
        position = listing.index("global_" + symbol + ":")
        heads = re.findall(r"; ===== DATA .*? \$([0-9A-F]{4}) =====", listing[:position])
        return int(heads[-1], 16)

    robot = address("PLAY_robot")
    floor, above, below, col = (
        address("PLAY_" + name) for name in ("floor", "above", "below", "col")
    )
    # Retained benchmark listings predate the fireHeld rename.
    fire_held = address("PLAY_fireHeld" if "global_PLAY_fireHeld:" in listing else "PLAY_held")
    portals = address("ROOM_portals")
    results = {}
    for name in ("TryClimb", "StartWalking", "Slide", "Fall", "Launch", "Jump", "Travel", "Walk"):
        # Keep the original report key when comparing listings across the rename.
        symbol = "(?:Teleport|Travel)" if name == "Travel" else name
        match = re.search(
            rf"; ===== PROC PLAY\.{symbol} \$([0-9A-F]+)\.\.\$([0-9A-F]+)", listing
        )
        pc, end = (int(value, 16) for value in match.groups())
        for value, tile, top, bottom in cases(name):
            cpu = MPU(memory=initial.copy())
            ram = cpu.memory
            cpu.pc = pc
            cpu.a = value if name == "Travel" else 0
            cpu.x = value if name == "Jump" else 0
            stick = value if name == "TryClimb" else 0
            initial_tag = 6 if name == "Travel" else 2
            ram[robot:robot + 11] = [20, 0, 80, 0, 0, 0, 0, 0, stick, initial_tag, value]
            ram[floor], ram[above], ram[below], ram[col] = tile, top, bottom, 4
            if name == "Walk":
                ram[portals], ram[fire_held] = 4, 0
                ram[0x600:0x604] = [value, 1, 0, 0]
                cpu.x = 6  # A/X point to the TickInput value at $0600.
            cpu.stPushWord(0x1FFF)
            for _ in range(4000):
                if cpu.pc == 0x2000:
                    break
                cpu.step()
            else:
                raise AssertionError((stem, name, value, hex(cpu.pc)))

            answer = ram[0xA0] if name in ("TryClimb", "Travel") else None
            tag = ram[robot + 9]
            payload = ram[robot + 10] if tag in (2, 6) else None
            if name == "TryClimb":
                up = stick & 1 and (tile in (22, 23) or top in (22, 23))
                down = stick & 2 and (tile in (22, 23) or bottom in (22, 23))
                assert answer == int(bool(up or down))
            else:
                expected = {
                    "StartWalking": (1, None), "Slide": (5, None), "Fall": (3, None),
                    "Launch": (2, 31), "Jump": (2, max(value - 1, 0)),
                    "Travel": (6, value - 1), "Walk": (6, 116),
                }[name]
                assert (tag, payload) == expected, (stem, name, value, tag, payload)
            results[name, value, tile, top, bottom] = (
                end - pc, cpu.processorCycles, answer, ram[robot:robot + 10], payload
            )
    return results


def main(work):
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["image", "goal", "routine", "cases", "bytes_A", "bytes_C",
                     "cycles_A", "cycles_C", "cycle_delta"])
    for case in ("robot-standalone", "robot-full"):
        for goal in ("O2", "O3", "Os"):
            before, after = (samples(work / build / goal / case) for build in "AC")
            assert before.keys() == after.keys()
            assert all(before[key][2:] == after[key][2:] for key in after)
            counts = Counter((key[0], *before[key][:2], *after[key][:2]) for key in after)
            for (name, old_size, old_time, size, time), count in sorted(counts.items()):
                writer.writerow([case, goal, name, count, old_size, size, old_time, time,
                                 time - old_time])


if __name__ == "__main__":
    main(Path(sys.argv[1]))
