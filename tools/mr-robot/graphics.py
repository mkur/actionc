"""Extract Mr. Robot's Atari graphics and PNG previews from the Micro-DOS disk."""

import argparse
import struct
import zlib
from pathlib import Path

from pack import BUILD, DISK, audit, byte_array

OUTPUT = BUILD / "graphics"

# Relocated addresses before room setup starts rewriting character RAM.
# The two complete CHBASE banks overlap the smaller, ready-to-use assets.
REGIONS = {
    "bank60": (0x6000, 0x6400),
    "bank64": (0x6400, 0x6800),
    "tiles": (0x6000, 0x6168),
    "text": (0x6400, 0x6568),
    "enemies": (0x6580, 0x66A0),
    "animations": (0x66A0, 0x6800),
    "cursor": (0x8728, 0x8750),
    "blast": (0x88FA, 0x8916),
    "climb": (0x8916, 0x8952),
    "shield": (0x8952, 0x898E),
    "head-p1": (0x898E, 0x89A8),
    "head-p0": (0x89A8, 0x89C2),
    "bodies": (0x89C2, 0x8AC2),
}


def robot_poses(memory, assets):
    """Follow the body pointers used by $95DF, including the repeated poses."""
    for slot in range(18):
        head = 13 * (slot // 9)
        body = audit.word(memory, 0x97C0 + 2 * slot)
        p0 = assets["head-p0"][head : head + 13] + memory[body : body + 16]
        p1 = assets["head-p1"][head : head + 13] + bytes(16)
        yield p0 + p1


def picture(memory, index):
    """The two records following the 22 rooms use the same screen decoder."""
    cpu = audit.MPU(memory=memory.copy(), pc=0x9B81)
    cpu.memory[0xBF] = index
    audit.run_to(cpu, 0x9C23)
    audit.check(audit.word(cpu.memory, 0x90) == 0x4C04 + audit.CELLS, "Bad picture size")
    return bytes(cpu.memory[0x4C04 : 0x4C04 + audit.CELLS])


def extract(memory):
    assets = {name: bytes(memory[start:end]) for name, (start, end) in REGIONS.items()}
    assets["robot"] = b"".join(robot_poses(memory, assets))
    assets["ending"] = picture(memory, 22)
    assets["title"] = picture(memory, 23)
    return assets


# Preview colors only. The original picks playfield hues from RANDOM at $9BAA.
PLAYFIELD = ("000000", "ffb64f", "ffffff", "4bb6fb")
PLAYER = ("000000", "ffffff", "427ee2", "a6e6ff")


def antic4(value):
    """Expand four two-bit pixels into eight display dots, leftmost pair first."""
    return bytes((value >> shift) & 3 for shift in (6, 6, 4, 4, 2, 2, 0, 0))


def mono(value, width=8):
    return bytes((value >> shift) & 1 for shift in range(width - 1, -1, -1))


def pmg(value, width=8):
    # A normal-width player bit spans one color clock, or two display dots.
    return bytes(bit for bit in mono(value, width) for _ in range(2))


def blocks(data, size):
    return [data[i : i + size] for i in range(0, len(data), size)]


def grid(images, columns, gap=0):
    """Arrange equal-sized images, each a sequence of indexed scanlines."""
    gutter = bytes([4]) * gap
    rows = []
    for group in blocks(images, columns):
        if rows and gap:
            rows.extend([bytes([4]) * len(rows[0])] * gap)
        rows.extend(gutter.join(line) for line in zip(*group, strict=True))
    return rows


def glyphs(data, expand=antic4):
    return blocks([expand(value) for value in data], 8)


def player(pose):
    p0, p1 = blocks(pose, 29)
    return [
        bytes(a | (b << 1) for a, b in zip(pmg(body), pmg(trim)))
        for body, trim in zip(p0, p1)
    ]


def png(rows, palette, scale=5):
    """Encode an indexed PNG with integer scaling using only the standard library."""

    def chunk(tag, data):
        checksum = zlib.crc32(tag + data)
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", checksum)

    header = struct.pack(">IIBBBBB", len(rows[0]) * scale, len(rows) * scale, 8, 3, 0, 0, 0)
    colors = bytes.fromhex("".join(palette) + "222b3c")
    pixels = bytearray()
    for row in rows:
        line = b"\0" + b"".join(bytes([pixel]) * scale for pixel in row)
        pixels.extend(line * scale)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"PLTE", colors)
        + chunk(b"IDAT", zlib.compress(pixels))
        + chunk(b"IEND", b"")
    )


def previews(assets):
    tiles = glyphs(assets["tiles"])
    yield "tiles", png(grid(tiles, 9, 1), PLAYFIELD)
    yield "text", png(grid(glyphs(assets["text"], mono), 9, 1), PLAYER)
    yield "animations", png(grid(glyphs(assets["animations"]), 4, 1), PLAYFIELD)

    # $9A51 composites six glyphs per enemy, three across and two down.
    enemies = [grid(glyphs(frame), 3) for frame in blocks(assets["enemies"], 48)]
    yield "enemies", png(grid(enemies, 3, 2), PLAYFIELD)
    poses = [player(frame) for frame in blocks(assets["robot"], 58)]
    yield "robot", png(grid(poses, 9, 2), PLAYER, 6)
    for name, height in (("climb", 30), ("blast", 28), ("cursor", 40)):
        shapes = blocks([pmg(value) for value in assets[name]], height)
        yield name, png(grid(shapes, len(shapes), 2), PLAYER, 6)

    # $8C7C positions P2 and P3 three clocks to either side of the robot.
    right, left = blocks(assets["shield"], 30)
    shield = [pmg((a << 6) | b, 14) for a, b in zip(left, right)]
    yield "shield", png(shield, PLAYER, 6)

    # The title uses block glyphs in the second bank, also in ANTIC mode 4.
    for name, font in (("title", glyphs(assets["text"])), ("ending", tiles)):
        cells = [font[code] for code in assets[name]]
        yield name, png(grid(cells, audit.COLUMNS), PLAYFIELD, 2)


def artwork(assets):
    """Pack the gameplay graphics for direct block copies by the Action! renderer."""
    # Keep the 27 x 11 logo. The belt and selector use the space below it.
    rows = blocks(assets["title"], audit.COLUMNS)
    logo = b"".join(row[7:34] for row in rows[:11])
    audit.check(set(logo) == {0, 27, 30}, "Unexpected title glyphs")

    # The ending spells THE END in bombs. Omit the empty border and center gap.
    rows = blocks(assets["ending"], audit.COLUMNS)
    ending = b"".join(row[10:30] for row in rows[2:7] + rows[9:14])
    audit.check(set(ending) == {0, 19} and ending.count(19) == 124, "Unexpected ending")

    # Keep both player planes bottom-aligned with the two 30-row ladder poses.
    poses = bytearray()
    for frame in blocks(assets["robot"], 58):
        for plane in blocks(frame, 29):
            poses.extend(b"\0" + plane)
    for frame in blocks(assets["climb"], 30):
        poses.extend(frame + bytes(30))

    # A single copy updates glyphs 1..11 for each animation phase.
    strips = blocks(assets["animations"], 32)
    phases = b"".join(row[i : i + 8] for i in range(0, 32, 8) for row in strips)
    lines = [
        "; Local data generated by tools/mr-robot/graphics.py",
        "MODULE ATARIART",
        *byte_array("logo", logo),
        *byte_array("ending", ending),
        *byte_array("terrain", assets["tiles"][: 40 * 8]),
        *byte_array("letters", assets["text"][8 : 27 * 8]),
        *byte_array("digits", assets["text"][33 * 8 : 43 * 8]),
        *byte_array("phases", phases),
        *byte_array("enemies", assets["enemies"]),
        *byte_array("poses", poses),
        *byte_array("shield", assets["shield"]),
        "ENDMODULE",
        "",
    ]
    return "\n".join(lines).encode("ascii")


def run(disk, output, check=False):
    memory = audit.relocate(audit.read_game(disk))
    assets = extract(memory)
    files = {f"{name}.bin": data for name, data in assets.items()}
    files.update({f"{name}.png": data for name, data in previews(assets)})
    files["atariart.act"] = artwork(assets)
    if not check:
        output.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        path = output / name
        if check:
            audit.check(path.read_bytes() == data, f"Stale graphics file {path}")
        else:
            path.write_bytes(data)
    return len(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "disk", type=Path, nargs="?", default=DISK, help="override the corpus ATR"
    )
    parser.add_argument(
        "-o", "--output", type=Path, default=OUTPUT, help=f"default: {OUTPUT}"
    )
    parser.add_argument("--check", action="store_true", help="compare files without writing")
    args = parser.parse_args()
    try:
        count = run(args.disk, args.output, args.check)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(f"{'Checked' if args.check else 'Wrote'} {count} files in {args.output}")


if __name__ == "__main__":
    main()
