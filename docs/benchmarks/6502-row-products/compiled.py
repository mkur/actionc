"""Reassemble real compiler listings and check their live indexed reads."""
from pathlib import Path
import re
import subprocess
import sys
from py65.devices.mpu6502 import MPU
from arithmetic import SITES
from check import load, observe, word


def assemble(folder, runtime):
    image = folder / ("robot-" + runtime)
    rebuilt = image.with_suffix(".rebuilt")
    subprocess.run(["mads", str(image.with_suffix(".asm")), "-s",
                    "-o:" + str(rebuilt), "-t:" + str(image.with_suffix(".lab"))], check=True)
    assert rebuilt.read_bytes() == image.with_suffix(".xex").read_bytes()
    return load(folder, runtime)


def sites(folder, runtime, lab, ram):
    # The instruction comments and labels below are from the same linked
    # compiler output. Never patch a window or rely on the old trial labels.
    asm = (folder / f"robot-{runtime}.asm").read_text()
    planes = set()
    for name, row, col, adjustment in SITES:
        proc = "MoveEnemy" if name.startswith("ENEMY") else {"SUPPORT": "Support", "TAKEITEM": "TakeItem"}[name]
        body = asm.split(f"; ===== PROC PLAY.{proc} ")[1].split("; ===== END PROC")[0]
        code = [(int(pc, 16), op.upper()) for op, pc in
                re.findall(r"^ +([^;\n]+?) +; \$([0-9A-Fa-f]{4}):", body, re.M)]
        ends = [i for i, (_, op) in enumerate(code) if op == "LDA ($AC),Y"
                and any("ADC.A GLOBAL_ROOM_CELLS" in s for _, s in code[i-8:i])]
        assert len(ends) == (3 if name.startswith("ENEMY") else 1), (name, ends)
        i = ends[int(name[-1]) if name.startswith("ENEMY") else 0]
        end, _ = code[i]
        prefix = {"inline": ("LDA.", row), "table": ("LDX.", row),
                  "index": ("LDY.", col)}[folder.name]
        begin = next(pc for pc, op in reversed(code[:i]) if op.startswith(prefix[0]) and op.endswith(prefix[1]))
        assert ram[end:end+2] == b"\xb1\xac"
        if folder.name == "table":
            addresses = [word(ram, pc+1) for pc, _ in code[:i] if pc >= begin and ram[pc] == 0xbd]
            high, low = addresses
            assert high == low + 20
            assert [ram[low+j] + 256*ram[high+j] for j in range(20)] == [40*j for j in range(20)]
            planes.add(low)
        yield name, begin, end, lab[row], lab[col], adjustment
    assert len(planes) == (folder.name == "table")


def check_addresses(folder, runtime, labels, ram):
    cpu = MPU(memory=ram)
    count = 0
    base = labels["GLOBAL_ROOM_CELLS"]
    for name, begin, end, y, x, adjustment in sites(folder, runtime, labels, ram):
        for row in range(20):
            r = row - adjustment
            if name.startswith("ENEMY") and not 2 <= r < 20:
                continue
            for col in range(256):
                pointer = 0xfffe if col & 1 else 0x50ff
                ram[base:base+2] = pointer.to_bytes(2, "little")
                ram[y], ram[x] = r, col
                for carry in (0, 1):
                    cpu.pc, cpu.sp, cpu.p = begin, 0xfd, cpu.UNUSED | carry
                    cpu.a, cpu.x, cpu.y = 0x63, 0xec, 0xd7
                    if folder.name == "index":
                        cpu.a, cpu.x = 40 * row & 255, 40 * row >> 8
                    for _ in range(40):
                        cpu.step()
                        if cpu.pc == end:
                            break
                    assert (cpu.pc, cpu.sp, cpu.y) == (end, 0xfd, col), (name, r, col)
                    actual = (word(ram, 0xac) + cpu.y) & 65535
                    assert actual == (pointer + 40 * row + col) & 65535, (name, r, col)
                    cpu.step()
                    assert cpu.a == ram[actual] and (cpu.p & 0x82) == (cpu.a & 128 or 2 * (cpu.a == 0))
                    count += 1
        if name == "SUPPORT" and folder.name == "index":
            # A/X can hold any 16-bit displacement here, including negative
            # bit patterns which never occur after the actual signed guard.
            for displacement in (0xff, 0x7fff, 0x8000, 0xff00, 0xffff):
                for col in range(256):
                    ram[base:base+2] = b"\xff\x50"
                    ram[x] = col
                    for carry in (0, 1):
                        cpu.pc, cpu.sp, cpu.p = begin, 0xfd, cpu.UNUSED | carry
                        cpu.a, cpu.x = displacement & 255, displacement >> 8
                        for _ in range(20):
                            cpu.step()
                            if cpu.pc == end:
                                break
                        assert (cpu.pc, cpu.sp, cpu.y) == (end, 0xfd, col)
                        assert word(ram, 0xac) == (0x50ff + displacement) & 65535
        if name == "SUPPORT" and folder.name != "index":
            ram[0x1fe:0x200] = b"\xff\x1f"
            for value in range(65536):
                cpu.pc, cpu.sp = labels["PROC_PLAY_SUPPORT"], 0xfd
                cpu.a, cpu.x, cpu.p = value & 255, value >> 8, cpu.UNUSED
                for _ in range(32):
                    cpu.step()
                    if cpu.pc in (begin, 0x2000):
                        break
                if value < 20:
                    assert cpu.pc == begin and cpu.sp == 0xfd
                else:
                    assert cpu.pc == 0x2000 and cpu.sp == 0xff and cpu.a == 0
    return count


def main(root):
    expected = {}
    for name in ("release-base", "index", "inline", "table"):
        folder = root / name
        for runtime in ("cart", "standalone"):
            labels, memory = assemble(folder, runtime)
            if name != "release-base":
                print(root.name, name, runtime, check_addresses(folder, runtime, labels, memory))
        for actors in (False, True):
            frames, total, peak = observe(folder, actors)
            assert frames == expected.setdefault(actors, frames)
            print(root.name, name, int(actors)*4, total, peak, flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable assertions")
    for path in sys.argv[1:]:
        main(Path(path).resolve())
