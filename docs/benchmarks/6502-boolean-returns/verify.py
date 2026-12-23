"""Measure the linked practice predicates, checking all 256 inputs."""
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "6502-loop-counters"))
from measure_masked import load, MPU


def verify(listing):
    ram = load(listing.with_suffix(".xex"))
    spans = {name: (int(start, 16), int(end, 16))
             for name, start, end in re.findall(
                 r"^; ===== PROC (ROOM\.Known|PLAY\.Ladder) \$(\w+)\.\.\$(\w+)",
                 listing.read_text().replace("\r\n", "\n"), re.M)}
    assert len(spans) == 2, listing
    for name, (entry, end) in spans.items():
        cycles = []
        for x in range(256):
            if name == "ROOM.Known":
                expected = (x <= 6 or x == 8 or 11 <= x <= 15 or 17 <= x <= 26
                            or 32 <= x <= 39 or x in (43, 44, 0x90))
            else:
                expected = x in (22, 23)
            cpu = MPU(memory=ram, pc=entry)
            cpu.a, cpu.sp = x, 0xFD
            ram[0xA0] = 0xCC
            ram[0x1FE:0x200] = b"\xff\x05"
            while cpu.pc != 0x600:
                assert entry <= cpu.pc < end and cpu.processorCycles < 1000, (name, x)
                cpu.step()
            assert cpu.a == ram[0xA0] == int(expected) and cpu.sp == 255, (name, x)
            cycles.append(cpu.processorCycles)
        print(listing.stem, name, end - entry, min(cycles), max(cycles), sum(cycles))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) < 2:
        raise SystemExit("use python3 verify.py listing.asm [...] with assertions enabled")
    for path in sys.argv[1:]:
        verify(Path(path))
