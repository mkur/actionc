"""Run the linked trial instructions up to the exact indirect load."""
from pathlib import Path
import sys
from py65.devices.mpu6502 import MPU
from check import load, word

ENEMY = ("LOCAL_PLAY_MOVEENEMY_BLOCK0_BLOCK1_BLOCK2_R", "LOCAL_PLAY_MOVEENEMY_BLOCK0_BLOCK1_C")
SITES = [
    ("SUPPORT", "PARAM_PLAY_SUPPORT_Y", "GLOBAL_PLAY_COL", 0),
    ("TAKEITEM", "LOCAL_PLAY_TAKEITEM_Y", "LOCAL_PLAY_TAKEITEM_X", 0),
    ("ENEMY0", *ENEMY, 0), ("ENEMY1", *ENEMY, 1), ("ENEMY2", *ENEMY, -1),
]


def rows(folder, runtime):
    lab, ram = load(folder, runtime)
    cpu = MPU(memory=ram)
    count = 0
    base = lab["GLOBAL_ROOM_CELLS"]
    for site, y, x, adjustment in SITES:
        begin = lab["AUDIT_" + site]
        end = lab["AUDIT_" + site + "_END"]
        assert ram[end:end+2] == b"\xb1\xac"
        for row in range(20):
            r = row - adjustment
            if site.startswith("ENEMY") and not 2 <= r < 20:
                continue
            for col in range(256):
                pointer = 0xfffe if col & 1 else 0x50ff
                ram[base:base+2] = pointer.to_bytes(2, "little")
                ram[lab[y]], ram[lab[x]] = r, col
                cpu.pc, cpu.sp = begin, 0xfd
                cpu.a, cpu.x, cpu.y = r, 0xec, 0xd7
                cpu.p = cpu.UNUSED | (col & 1)
                if folder.name == "index-five":
                    cpu.a, cpu.x = 40 * row & 255, 40 * row >> 8
                for _ in range(40):
                    cpu.step()
                    if cpu.pc == end:
                        break
                assert cpu.pc == end and cpu.sp == 0xfd
                actual = (word(ram, 0xac) + cpu.y) & 65535
                assert actual == (pointer + 40 * row + col) & 65535, (site, r, col)
                count += 1
    return count


def guards(folder, runtime):
    lab, ram = load(folder, runtime)
    cpu = MPU(memory=ram)
    ram[0x1fe:0x200] = b"\xff\x1f"
    start, body = lab["PROC_PLAY_SUPPORT"], lab["AUDIT_SUPPORT"]
    for y in range(65536):
        cpu.pc, cpu.sp = start, 0xfd
        cpu.a, cpu.x, cpu.p = y & 255, y >> 8, cpu.UNUSED
        for _ in range(24):
            cpu.step()
            if cpu.pc in (0x2000, body):
                break
        if y < 20:
            assert cpu.pc == body and cpu.sp == 0xfd
        else:
            assert cpu.pc == 0x2000 and cpu.sp == 0xff and cpu.a == 0


def products(root, runtime):
    for name in ("control", "shared", "exact"):
        lab, ram = load(root / name, runtime)
        cpu = MPU(memory=ram)
        ram[0x1fe:0x200] = b"\xff\x1f"
        for k, shift in ((24, 1), (40, 2)):
            for n in range(256):
                lo, hi = n*k & 255, n*k >> 8
                for carry in (0, 1):
                    seed = bytes(i ^ (carry*255) for i in range(0x81, 0x89))
                    ram[0x81:0x89] = seed
                    cpu.pc, cpu.sp = lab["PROC_ACTIONC_MULTB"], 0xfd
                    cpu.a, cpu.x, cpu.y = n, k if name == "control" else shift, 0xec
                    cpu.p = cpu.UNUSED | carry
                    for _ in range(150):
                        cpu.step()
                        if cpu.pc == 0x2000:
                            break
                    assert (cpu.pc, cpu.sp, cpu.a, cpu.x, cpu.y) == (0x2000, 255, lo, hi, 0)
                    if name == "shared":
                        assert ram[0x81:0x89] == seed[:1] + bytes([n, hi]) + seed[3:]
                    else:
                        assert ram[0x81:0x89] == bytes([seed[0], 0, n, 0, seed[4], lo, hi, seed[-1]])


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable assertions")
    for path in sys.argv[1:]:
        root = Path(path)
        for runtime in ("cart", "standalone"):
            products(root, runtime)
            guards(root / "table-y-five", runtime)
            tested = sum(rows(root / method, runtime)
                         for method in ("index-five", "table-five", "shift-five", "table-y-five", "shift-y-five"))
            print(root.name, runtime, tested, "address checks, 65536 signed guards, 3072 products")
