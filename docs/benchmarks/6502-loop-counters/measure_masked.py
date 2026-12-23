"""Check linked Unlimited Bobs builds and time the Action! compositor.

Pass one or more filename stems, each with a matching .asm and .xex.
Use Python 3.10+, py65 1.2.0 and optionally Atari800 7.3.1.
"""

import argparse
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile

from py65.devices.mpu6502 import MPU


def load(path):
    data = path.read_bytes()
    ram = bytearray(65536)
    while data:
        if data.startswith(b"\xff\xff"):
            data = data[2:]
        start, end = struct.unpack_from("<HH", data)
        size = end - start + 1
        assert 0 < size <= len(data) - 4
        ram[start:end + 1] = data[4:4 + size]
        data = data[4 + size:]
    return ram


def measure(stem, assembly=False):
    listing = Path(stem + ".asm").read_text()
    image = Path(stem + ".xex")
    ram = load(image)
    procs = {k: (int(lo, 16), int(hi, 16)) for k, lo, hi in re.findall(
        r"^; ===== PROC UNLIMITED_BOBS\.(\w+) \$(\w+)\.\.\$(\w+)", listing, re.M
    )}
    objects = {k: int(a, 16) for k, a in re.findall(
        r"^global_UNLIMITED_BOBS_(\w+):\n[^\n]*?; \$(\w+):", listing, re.M
    )}

    def call(proc, arg=0):
        cpu = MPU(memory=ram, pc=procs[proc][0])
        cpu.cycletime = MPU.cycletime.copy()
        cpu.cycletime[0xce] = 6  # DEC absolute in py65 1.2.0
        cpu.a, cpu.sp = arg, 0xfd
        ram[0x11] = 255
        ram[0x1fe:0x200] = b"\xff\x05"
        while cpu.pc != 0x600:
            assert cpu.processorCycles < 500_000 and ram[cpu.pc], (proc, hex(cpu.pc))
            cpu.step()
        assert cpu.sp == 255
        return cpu

    for name in ("BuildShiftedBobs", "BuildRowOffsets", "SelectEffect"):
        call(name)
    mask, pixel = objects["shiftedMasks"], objects["shiftedPixels"]
    tables = bytes(ram[mask:mask + 256] + ram[pixel:pixel + 256])
    kernel = "CompositeBob" if assembly else "CompositeBobAction"
    lo, hi = procs[kernel]
    # Pin the physical observations to the measured layout. A changed
    # binding needs a fresh review of the observable cells.
    if not assembly:
        for key, address in zip(("dest", "row", "col", "index", "mask", "pixel"),
                                (0xa0, 0xa2, 0xa3, 0xe0, 0xe1, 0xe2)):
            assert f"local_UNLIMITED_BOBS_CompositeBobAction_{key} = ${address:04X}" in listing
    carries_x = b"\x86\xe0" in ram[lo:hi]
    times = {}

    def sprite(dest, start):
        ram[0xa0:0xa4] = ram[0xe0:0xe4] = b"\xcd" * 4
        struct.pack_into("<H", ram, objects["bobDestination"], dest)
        ram[objects["bobSpriteIndex"]] = start
        accepted = 0x1000 <= dest < 0x6c00
        expected = ram[0xf00:0x7000]
        for n in range(48):
            addr = dest + (n // 3) * 40 + n % 3
            value = (n * 71) & 255
            ram[addr] = value
            i = (start + n) & 255
            expected[addr - 0xf00] = (value & tables[i]) | tables[256 + i] if accepted else value
        cpu = call(kernel)
        assert ram[0xf00:0x7000] == expected, (stem, dest, start)
        if assembly:
            return cpu.processorCycles
        if accepted:
            assert ram[0xa0:0xa4] == struct.pack("<HBB", dest + 640, 17, 3)
            assert (ram[0xe0], ram[0xe3]) == ((start + 48) & 255, 2)
            assert (cpu.a, cpu.y, cpu.p & 0x83) == (17, 3, 3)
            assert cpu.x == (start + (48 if carries_x else 47)) & 255
        else:
            assert ram[0xa0:0xa4] == ram[0xe0:0xe4] == b"\xcd" * 4
        return cpu.processorCycles

    for start in range(256):
        for dest in (0x1000, 0xfff, 0x30fe, 0x6bff, 0x6c00):
            sprite(dest, start)
    assert tables == ram[mask:mask + 256] + ram[pixel:pixel + 256]
    for dest, start in ((0x1010, 64), (0x30fe, 128)):
        times[dest] = sprite(dest, start)
    ram[0x3010:0x4e10] = bytes(7680)
    draw = call("DrawFrame", 1).processorCycles
    branch = procs["FrameVbi"][0] + 3
    assert ram[branch - 3:branch + 1] == struct.pack("<BHB", 0xad, objects["frameReady"], 0xf0)
    print(stem, image.stat().st_size, hi - lo, *times.values(), draw,
          f"tables=${mask:04X},${pixel:04X} VBI branch=${branch:04X}", flush=True)
    return (tables, ram[0x3010:0x4e10]), branch


def monitor_output(stem, system, monitor):
    # Some Atari800 builds rewrite the configuration during ROM discovery
    # even with automatic saving disabled. Isolate that initialization too.
    with tempfile.TemporaryDirectory() as home:
        config = Path(home) / "atari800.cfg"
        config.write_text("Atari 800 Emulator, Version 7.3.1\nCARTRIDGE_TYPE=0\n")
        run = subprocess.run(
            ["atari800", "-config", str(config), "-no-autosave-config", "-xl",
             "-xl-rev", "altirra", "-nobasic", "-nosound", "-no-video-accel",
             "-turbo", "-refresh", "1", "-" + system, "-monitor", "-run",
             str(Path(stem + ".xex").resolve())],
            input=monitor.encode(), stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            cwd=home, env={**os.environ, "HOME": home, "SDL_VIDEODRIVER": "dummy",
                           "SDL_AUDIODRIVER": "dummy"},
            check=True, timeout=420,
        )
    return run.stdout.decode(errors="replace")


def frames(stem, branch, system):
    monitor = f"bpc {branch:04X}\n" + "cont\n" * 5100 + "quit\n"
    samples = re.findall(r"A=(\w\w) X=\w\w Y=\w\w S=\w\w P=\S+ PC=" + f"{branch:04X}",
                         monitor_output(stem, system, monitor))
    assert len(samples) == 5100 and set(samples) == {"00", "01"}
    ready = [n for n, a in enumerate(samples) if a == "01"]
    # The last ready frame in each timed effect is its black publication.
    # Check the measured span so a long active gap cannot split an effect.
    duration = 1000 if system == "pal" else 1200
    gaps = []
    for _ in range(4):
        end = ready.index(ready[0] + duration - 1)
        gaps.extend(b - a for a, b in zip(ready[:end], ready[1:end]))
        assert ready[end + 1] - ready[end] > 5
        ready = ready[end + 1:]
    print(system, "one", gaps.count(1), "two", gaps.count(2),
          "longer", [n for n in gaps if n > 2], flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O so the checks execute")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stems", nargs="+")
    parser.add_argument("--frames", action="store_true")
    parser.add_argument("--assembly", help="optional assembly-default control stem")
    args = parser.parse_args()
    control = measure(args.assembly, assembly=True)[0] if args.assembly else None
    for stem in args.stems:
        actual, pc = measure(stem)
        if control is None:
            control = actual
        assert control == actual, stem
        if args.frames:
            for system in ("pal", "ntsc"):
                frames(stem, pc, system)
