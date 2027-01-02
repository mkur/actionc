"""Check linked game behavior and count 6502 cycles, including taken page crossings."""
from collections import defaultdict
import csv
from itertools import product
from pathlib import Path
import re
import struct
import sys

from py65.devices.mpu6502 import MPU

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / '6502-direct-variants'))
from cycles import samples


def linked(stem):
    listing = stem.with_suffix('.asm').read_text()
    data = stem.with_suffix('.xex').read_bytes()
    start, last = struct.unpack_from('<HH', data, 2)
    ram = [0] * 65536
    ram[start:last + 1] = data[6:6 + last - start + 1]
    result = {}

    def address(name):
        label = 'global_' + name
        offset = re.search(label + r' = ACTIONC_ORIGIN \+ \$([\dA-F]+)', listing)
        if offset:
            return start + int(offset[1], 16)
        prefix = listing[:listing.index(label + ':')]
        return int(re.findall(r'; ===== DATA .*? \$([\dA-F]{4}) =====', prefix)[-1], 16)

    entries = dict(re.findall(r'; ===== PROC (\S+) \$([\dA-F]+)\.\.', listing))

    def call(name, key, a=0):
        cpu = MPU(memory=ram, pc=int(entries[name], 16))
        cpu.a = a
        stack = cpu.sp
        cpu.stPushWord(0x1fff)
        for _ in range(250000):
            cpu.step()
            if cpu.pc == 0x2000:
                assert cpu.sp == stack
                result[name, key] = (cpu.processorCycles, None)
                return
        raise AssertionError((stem, name, key, hex(cpu.pc)))

    dirty = address('MACHINE_dirtySlot')
    spans = address('MACHINE_spans')
    count = address('MACHINE_spanCount')
    ram[0xd40b] = 100
    ram[spans:spans + 2] = [0, 0x9c]
    ram[address('MACHINE_widths')] = 1
    ram[0x9c00] = 0x93
    glyphs = list(range(192))
    ram[0x9940:0x9a00] = glyphs
    for direct, cases in ((True, [1, 2, 4, 8]), (False, range(16))):
        for mask in cases:
            ram[0xa53f:0xa601] = [0xff] * 194
            flags = [(mask >> i) & 1 for i in range(4)]
            if direct:
                call('MACHINE.PublishSlot', mask, flags.index(1) * 48)
            else:
                ram[count] = 1
                ram[0xa000] = 0
                ram[dirty:dirty + 4] = flags
                call('MACHINE.Present', mask)
                assert ram[dirty:dirty + 4] == [0] * 4 and ram[count] == 0
                assert ram[0xa000] == 0x93
            expected = [n if flags[n // 48] else 0xff for n in glyphs]
            assert ram[0xa53f:0xa601] == [0xff, *expected, 0xff]

    cells = address('ROOM_cells')
    cells = ram[cells] + 256 * ram[cells + 1]
    spawn, foes, pads = (address('ROOM_' + s) for s in ('spawn', 'foes', 'pads'))
    rooms = 22 if stem.name == 'robot-full' else 1
    for index in reversed(range(rooms + 1)):
        call('ROOM.Load', index, index)
        assert ram[0xa0] == int(index == rooms)
        state = (ram[cells:cells + 800], ram[spawn:spawn + 8], ram[foes:foes + 8], ram[pads:pads + 8])
        key = ('ROOM.Load', index)
        result[key] = (result[key][0], state)

    # Room zero initialized the row pointers. Exercise both secondary TileAt calls.
    bot = address('PLAY_bots')
    # Retained benchmark listings predate the enemySlot rename.
    enemy_slot = address('PLAY_enemySlot' if 'global_PLAY_enemySlot' in listing else 'PLAY_cursor')
    for below, above, random in product((0, 22), (0, 22), (0, 1, 100)):
        ram[enemy_slot] = 3
        ram[bot:bot + 7] = [40, 12, 1, 1, 0, 1, 0]
        for row, tile in enumerate((above, 17, below), 7):
            ram[cells + row * 40 + 10] = tile
        call('PLAY.MoveEnemy', (below, above, random), random)
        dy = (1 if below else -1 if above else 0) if random < 100 else 0
        dx = -1 if dy and not random & 1 else 1
        assert ram[enemy_slot] == 0
        assert bytes(ram[bot:bot + 7]) == struct.pack('<BBBhh', 40 + int(dy == 0), 12 + dy, 1, dx, dy)

    for key, (_, cycles, *state) in samples(stem).items():
        result['PLAY.' + key[0], key[1:]] = (cycles, state)
    return result


def main(work):
    assert __debug__
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'goal', 'routine', 'paths', 'cycles_A_min', 'cycles_A_max',
                     'cycles_B_min', 'cycles_B_max', 'delta_min', 'delta_max'])
    for case, goal in product(('robot-standalone', 'robot-full'), ('O2', 'O3', 'Os')):
        a, b = [linked(work / build / goal / case) for build in 'AB']
        assert a.keys() == b.keys()
        groups = defaultdict(list)
        for key, (cycles, state) in a.items():
            assert state == b[key][1], (case, goal, key)
            groups[key[0]].append((cycles, b[key][0], b[key][0] - cycles))
        for name, pairs in sorted(groups.items()):
            bounds = [x for values in zip(*pairs) for x in (min(values), max(values))]
            writer.writerow([case, goal, name, len(pairs), *bounds])


if __name__ == '__main__':
    main(Path(sys.argv[1]))
