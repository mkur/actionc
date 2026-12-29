"""Run linked A/B/C paths, including page crossings and POKEY writes."""
from collections import Counter
from pathlib import Path
import re
import struct
import sys

from images import write

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / '6502-direct-variants'))
from cycles import MPU, samples


class Memory(bytearray):
    def __init__(self, data):
        super().__init__(data)
        self.writes = []

    def __setitem__(self, index, value):
        if isinstance(index, int) and 0xD200 <= index < 0xD210:
            self.writes.append((index, value))
        super().__setitem__(index, value)


def movement(stem):
    listing = stem.with_suffix('.asm').read_text()
    data = stem.with_suffix('.xex').read_bytes()
    start, last = struct.unpack_from('<HH', data, 2)
    ram = bytearray(65536)
    ram[start:last+1] = data[6:6+last-start+1]

    def address(name):
        prefix = listing[:listing.index('global_PLAY_' + name + ':')]
        return int(re.findall(r'; ===== DATA .*? \$([0-9A-F]{4}) =====', prefix)[-1], 16)

    # Size optimization can merge Ladder's two exits into ROOM.Known.
    # Allow exactly those two procedures and check both ABI results.
    ranges = {name: (int(lo, 16), int(hi, 16)) for name, lo, hi in re.findall(
        r'; ===== PROC (ROOM\.Known|PLAY\.Ladder) \$(\w+)\.\.\$(\w+)', listing)}
    assert len(ranges) == 2
    for name, (entry, end) in ranges.items():
        for value in range(256):
            cpu = MPU(memory=ram, pc=entry)
            cpu.a, ram[0xA0] = value, 0xCC
            cpu.stPushWord(0x1FFF)
            while cpu.pc != 0x2000:
                assert cpu.processorCycles < 500 and any(lo <= cpu.pc < hi for lo, hi in ranges.values())
                cpu.step()
            known = (value <= 6 or value == 8 or 11 <= value <= 15 or 17 <= value <= 26
                     or 32 <= value <= 39 or value in (43, 44, 0x90))
            expected = int(known if name == 'ROOM.Known' else value in (22, 23))
            assert cpu.a == ram[0xA0] == expected and cpu.sp == 255, (name, value)
            yield (name, value), (end-entry, cpu.processorCycles, None, expected)

    robot, floor = address('robot'), address('floor')
    heading = re.search(r'; ===== PROC AUDIO\.Movement \$(\w+)\.\.\$(\w+)', listing)
    entry, end = (int(value, 16) for value in heading.groups())
    body = listing[heading.end():].split('; =====', 1)[0]
    boundary = re.search(r'LDA\.A global_PLAY_robot\+9 +; \$(\w+):', body)
    suffix = int(boundary[1], 16)
    prefix = body[:boundary.start()]
    spills = len(set(re.findall(r'spill_AUDIO_Movement_\d+', prefix)))
    # All 256 directions against all classes of floor used by Movement,
    # then all 256 floors in each of four masked directions.
    cases = {(stick, tile, 1, 0) for stick in range(256) for tile in (0, 4, 22, 23, 24)}
    cases.update((stick, tile, 1, 0) for tile in range(256) for stick in (0, 4, 8, 12))
    cases.update((stick, tile, tag, phase) for stick in (0, 4, 8, 12)
                 for tile in (0, 4, 22, 23, 24)
                 for tag, phase in [(2, 22), (2, 23), (2, 31), (6, 116), (6, 60), (6, 1)])
    for stick, tile, tag, phase in sorted(cases):
        mem = Memory(ram)
        cpu = MPU(memory=mem, pc=entry)
        mem[robot:robot+11] = bytes([20, 0, 80, 0, 0, 0, 0, 0, stick, tag, phase])
        mem[floor] = tile
        cpu.stPushWord(0x1FFF)
        elapsed = None
        for _ in range(2000):
            if cpu.pc == suffix:
                elapsed = cpu.processorCycles
            if cpu.pc == 0x2000:
                break
            cpu.step()
        assert elapsed is not None and cpu.pc == 0x2000 and cpu.sp == 255, stem
        key = (stick, tile, tag, phase)
        yield ('bindings', *key), (suffix-entry, elapsed, spills, ())
        yield ('Movement', *key), (end-entry, cpu.processorCycles, None, tuple(mem.writes))


def observations(stem):
    paths = dict(movement(stem))
    for key, (size, cycles, answer, robot, payload) in samples(stem).items():
        if key[0] in ('TryClimb', 'Jump', 'Walk'):
            paths[key] = (size, cycles, None, (answer, robot, payload))
    return paths


def rows(work):
    for case in ('robot-standalone', 'robot-full'):
        for goal in ('O2', 'O3', 'Os'):
            stem = lambda build: work / build / goal / case
            a = observations(stem('A'))
            b = observations(stem('B'))
            c = observations(stem('C'))
            assert a.keys() == b.keys() == c.keys()
            counts = Counter()
            for key, old in a.items():
                assert old[3] == b[key][3] == c[key][3], (case, goal, key)
                if key[0] in ('bindings', 'Movement'):
                    assert max(b[key][1], c[key][1]) < old[1]
                counts[key[0], *old[:3], *b[key][:3], *c[key][:3]] += 1
            for (name, *values), count in sorted(counts.items()):
                fields = [f'{item}_{build}' for build in 'ABC' for item in ('bytes', 'cycles', 'spills')]
                yield dict(case=case, goal=goal, name=name, count=count, **dict(zip(fields, values)))


if __name__ == '__main__':
    assert __debug__
    write(Path(sys.argv[2]), list(rows(Path(sys.argv[1]))))
