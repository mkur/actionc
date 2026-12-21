"""Compare decode.act against the supplied Micro-DOS edition, without exporting maps."""

import argparse
import csv
import hashlib
import struct
import sys
from pathlib import Path

from py65.devices.mpu6502 import MPU

GAME_SHA256 = "300c632682eee98abe856b8f7a9e90985abe85f7466fd2c38ab48ecaf8fe0401"
COLUMNS, ROWS = 40, 20
CELLS = COLUMNS * ROWS
PLAYER, ENEMY, PORTAL, PILL = 0x2C, 0x2B, 0x0B, 0x12


def check(condition, message):
    if not condition:
        raise ValueError(message)


def word(data, offset):
    return struct.unpack_from("<H", data, offset)[0]


def read_game(path):
    """Follow just MRROBOT.COM in the headerless 128-byte-sector image."""
    data = path.read_bytes()
    check(len(data) == 1040 * 128, "Expected the 133120-byte Micro-DOS image")

    def sector(number):
        check(1 <= number <= 1040, "Invalid disk sector")
        return data[(number - 1) * 128 : number * 128]

    entry = sector(361)[16:32]
    check(entry[5:] == b"MRROBOT COM", "Unexpected directory entry")
    number = word(entry, 3)
    game = bytearray()
    visited = set()
    while number:
        check(number not in visited, "Loop in MRROBOT.COM sector chain")
        visited.add(number)
        block = sector(number)
        check(block[125] >> 2 == 1 and block[127] <= 125, "Invalid sector trailer")
        game.extend(block[: block[127]])
        number = (block[125] & 3) * 256 + block[126]
    check(len(visited) == word(entry, 1), "Incorrect sector count")
    check(hashlib.sha256(game).hexdigest() == GAME_SHA256, "Unknown program revision")
    return game


def run_to(cpu, stop):
    for _ in range(150_000):
        if cpu.pc == stop:
            return
        if cpu.pc == 0x8011:  # Let the original clock wait observe a new tick.
            cpu.memory[0x14] = (cpu.memory[0x14] + 1) & 255
        cpu.step()
    raise ValueError(f"Original program did not reach ${stop:04x}")


def relocate(game):
    cpu = MPU(memory=bytearray(65536), pc=0x1FD9)
    cpu.memory[0x1FD3 : 0x1FD3 + len(game)] = game
    run_to(cpu, 0x8750)
    return cpu.memory


def load_probe(path):
    """Load the standalone XEX's code and RUNAD segments."""
    xex = path.read_bytes()
    start, end = struct.unpack_from("<HH", xex, 2)
    check(xex[:2] == b"\xff\xff" and start == 0x3000 and end < 0x7000, "Unexpected XEX")
    check(len(xex) == end - start + 13, "Unexpected XEX segment size")
    check(xex[-6:-2] == b"\xe2\x02\xe3\x02", "Missing RUNAD")
    memory = bytearray(65536)
    memory[start : end + 1] = xex[6:-6]
    return memory, word(xex, len(xex) - 2)


def decode(probe, record, expected_status=0):
    template, entry = probe
    mem = template.copy()
    cpu = MPU(memory=mem, pc=entry)
    struct.pack_into("<HB", mem, 0x7000, len(record), 0xFF)
    mem[0x8000 : 0x8000 + len(record)] = record
    mem[0x8FFF] = mem[0x9000 + CELLS] = 0xAA
    for _ in range(150_000):
        cpu.step()
        if mem[0x7002] != 0xFF:
            check(mem[0x7002] == expected_status, "Wrong decoder status")
            check(mem[0x8FFF] == mem[0x9000 + CELLS] == 0xAA, "Grid overrun")
            return mem[0x9000 : 0x9000 + CELLS], cpu.processorCycles
    raise ValueError("Action! probe did not finish")


def check_boundaries(probe):
    # Counter zero represents 256 extra copies. $10 gains its display bit.
    sample = bytes([0x80, 0] * 3 + [0x90, 28, 0xFF])
    cells, _ = decode(probe, sample)
    check(cells == bytes(771) + bytes([0x90]) * 29, "Unusual run length failed")
    decode(probe, sample + b"\0", 1)
    decode(probe, bytes(513), 1)
    decode(probe, b"\xff", 1)
    decode(probe, b"\x80", 2)
    decode(probe, sample[:-1], 2)
    decode(probe, bytes([0x80, 255] * 4 + [0xFF]), 3)


def check_transporters(mem, portals):
    """Exercise the game's destination selector for every cursor and entrance."""
    if not portals:
        return
    check(len(portals) == 4, "Expected four occupied transporter slots")
    for cursor in range(4):
        for entrance in portals:
            cpu = MPU(memory=mem.copy(), pc=0x8B0A)
            cpu.memory[0x4028] = cursor
            cpu.memory[0xAD], cpu.memory[0xAE] = entrance
            run_to(cpu, 0x8B4F)
            slot = (cursor + 1) % 4
            if portals[slot] == entrance:
                slot = (slot + 1) % 4
            x, y = portals[slot]
            check(cpu.memory[0x4028] == slot, "Transporter selection mismatch")
            check(
                (cpu.memory[0xAB], cpu.memory[0xAC]) == (4 * x + 44, 8 * y + 72),
                "Transporter destination mismatch",
            )


def audit_room(template, probe, index):
    mem = template.copy()
    cpu = MPU(memory=mem, pc=0x80BA)
    mem[0xBF] = index
    start = 0x6832 + word(mem, 0x6800 + 2 * index)
    end = 0x6832 + word(mem, 0x6802 + 2 * index)
    record = mem[start:end]
    cells, cycles = decode(probe, record)

    # Compare before the game consumes actor markers and draws the room.
    run_to(cpu, 0x9BD5)
    check(word(mem, 0x8E) == start, "Record start mismatch")
    run_to(cpu, 0x9C23)
    check(
        word(mem, 0x8E) == end - 1 and word(mem, 0x90) == 0x4C04 + CELLS,
        "Original record length mismatch",
    )
    check(cells == mem[0x4C04 : 0x4C04 + CELLS], "Decoded cells differ")

    # The game initializes object slots in reverse screen order.
    run_to(cpu, 0x7F7C)

    def markers(code):
        return [
            (i % COLUMNS, i // COLUMNS)
            for i in reversed(range(CELLS))
            if cells[i] == code
        ]

    players, enemies, portals = map(markers, (PLAYER, ENEMY, PORTAL))
    x, y = players[-1]
    check((x, y) == (mem[0x5410], mem[0x5411]), "Player start mismatch")
    check(
        (4 * x + 44, 8 * y + 80) == (mem[0xAB], mem[0xAC]), "Player position mismatch"
    )
    check(len(enemies) == mem[0x4067] <= 4, "Enemy count mismatch")
    check(len(portals) == mem[0x4028] <= 4, "Transporter count mismatch")
    check(cells.count(PILL) == mem[0x5412], "Pickup count mismatch")
    for i, (column, row) in enumerate(enemies):
        check(
            (4 * column, 2 * (row - 1)) == (mem[0x4084 + i], mem[0x408C + i]),
            "Enemy position or slot mismatch",
        )
    for i, point in enumerate(portals):
        check(point == (mem[0x4020 + i], mem[0x4024 + i]), "Transporter slot mismatch")
    check_transporters(mem, portals)
    terrain = bytes(0 if cell in (PLAYER, ENEMY) else cell for cell in cells)
    for base in (0x4804, 0x4C04):
        check(terrain == mem[base : base + CELLS], "Initial terrain mismatch")
    return (
        index + 1,
        len(record),
        len(set(cells)),
        len(players),
        x,
        y,
        len(enemies),
        len(portals),
        cells.count(PILL),
        cells.count(0x13),
        cycles,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("disk", type=Path)
    parser.add_argument("probe", type=Path)
    args = parser.parse_args()
    game = relocate(read_game(args.disk))
    probe = load_probe(args.probe)
    check_boundaries(probe)
    report = csv.writer(sys.stdout, lineterminator="\n")
    report.writerow(
        (
            "room",
            "packed_bytes",
            "distinct_codes",
            "start_markers",
            "start_column",
            "start_row",
            "enemies",
            "transporters",
            "pickups",
            "bombs",
            "decode_cycles",
        )
    )
    for index in range(22):
        try:
            report.writerow(audit_room(game, probe, index))
        except ValueError as error:
            raise SystemExit(f"Room {index + 1} failed. {error}") from error


if __name__ == "__main__":
    main()
