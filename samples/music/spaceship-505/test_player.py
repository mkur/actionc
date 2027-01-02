"""Check the legacy OBX, library player and VBXE Bobs VBI against the stereo stream."""
import argparse
from pathlib import Path
import statistics
import struct
from tempfile import TemporaryDirectory
import zlib

from player import BASE, HERE, export, word
from atari import Atari, INIT_WRITES, compile_host, expected_writes

RAW = zlib.decompress((HERE / "stereo.z").read_bytes())
TICKS = len(RAW) // 11
PROBE_WRITES = [(31, 0), (31, 3)]


def check_ticks(label, mem, start, stop, demo=False):
    saved_zp = mem[:256]
    saved_sp = mem.cpu.sp
    ntsc = mem[0xd014] == 15
    costs = []
    tick = 0
    for frame in range(2 * TICKS * (6 if ntsc else 5) // 5):
        if demo:
            mem[0xa007:0xa009] = [0xff, 0xff]
        cost = mem.run(start, stop)
        if demo:
            # No foreground frames. Even a repeated picture must flip to
            # the last prepared page ($6C000) and chain to SYSVBV.
            assert mem[0xa007:0xa009] == [0xc0, 6]
        assert mem.cpu.sp == saved_sp
        if ntsc and frame % 6 == 5:
            assert not mem.trace
            continue
        assert mem.trace == expected_writes(RAW, tick % TICKS), (label, frame, tick)
        tick += 1
        costs.append(cost)
    assert tick == 2 * TICKS and mem[:256] == saved_zp
    print(label, "NTSC" if ntsc else "PAL", tick, "music ticks, min / mean / max",
          min(costs), round(statistics.mean(costs), 2), max(costs))


def check_obx(segment, ntsc):
    mem = Atari(ntsc=ntsc)
    mem[BASE:BASE + len(segment) - 6] = segment[6:]
    mem[0x600:0x603] = bytes([0x20]) + word(BASE)
    saved_zp = mem[:256]
    mem.run(0x600, 0x603)
    assert mem.trace == INIT_WRITES and mem[:256] == saved_zp
    mem[0x601:0x603] = word(BASE + 3)
    check_ticks("stereo.obx", mem, 0x600, 0x603)


def check_module(mode):
    source = """MODULE PROFILE
USE ATARI.POKEY.STREAM AS Player
USE MUSIC.SPACESHIP505 AS Tune
VOLATILE CARD entry=$0601
PROC Ready=$0700()
PROC Main()
  entry=@Player.Tick
  Player.Init(@Tune.Stream)
  Ready()
RETURN
ENDMODULE
"""
    with TemporaryDirectory() as work:
        image = compile_host(Path(work), source, mode, HERE.parents[1])
    for ntsc in (False, True):
        mem = Atari(ntsc=ntsc)
        mem.run(mem.load(image), 0x700, 5000)
        assert mem.trace == INIT_WRITES
        mem[0x600] = 0x20  # JSR to the exported entry, including RTS in timings
        check_ticks(mode, mem, 0x600, 0x603)


def check_demo(path, ntsc, stereo):
    mem = Atari(stereo=stereo, ntsc=ntsc)
    image = path.read_bytes()
    first, last = struct.unpack_from("<HH", image, 2)
    assert 0x2000 == first <= last < 0x9c00  # ANTIC display list
    # Working arrays can extend past the XEX payload. Only the 35-byte
    # caption list may use this 1 KiB block below the VBXE window.
    guard = [0xa5] * (0x400 - 35)
    mem[0x9c00 + 35:0xa000] = guard
    # The revision and idle status suffice to reach SETVBV. No scanout.
    mem[0xd640:0xd642] = [0x10, 0x26]
    mem.run(mem.load(image), 0xe45c, 3_000_000)
    assert mem[0x9c00 + 35:0xa000] == guard, "working storage overlaps ANTIC list"
    assert mem.cpu.a == 6
    vbi = mem.cpu.x * 256 + mem.cpu.y
    assert mem.trace[:2] == PROBE_WRITES and mem.reset is None
    if stereo:
        assert mem.trace[2:] == INIT_WRITES
        check_ticks(path.name, mem, vbi, 0xe45f, demo=True)
    else:
        assert mem.trace == PROBE_WRITES
        for _ in range(6):
            mem[0xa007:0xa009] = [0xff, 0xff]
            mem.run(vbi, 0xe45f)
            assert mem[0xa007:0xa009] == [0xc0, 6] and not mem.trace


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--module", action="store_true", help="compile and time both standalone modes")
    parser.add_argument("demos", nargs="*", type=Path)
    args = parser.parse_args()
    obx = export(RAW, check=True)
    if args.module:
        for mode in ("mir6502", "optimized"):
            check_module(mode)
    for standard in (False, True):
        check_obx(obx, standard)
        for demo in args.demos:
            for audio in (False, True):
                check_demo(demo, standard, audio)
