"""Run final standalone images through the existing game and 64-frame probes."""
from collections import defaultdict
from itertools import product
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

from py65.devices.mpu6502 import MPU

from report import procedure
from collect import HERE, write

sys.path.insert(0, str(HERE.parent / '6502-loop-registers'))
import paths
import cycles


class FixedBranch(MPU):
    """Retain taken-branch cost and all indexed read crossings."""
    def BranchRelAddr(self):
        super().BranchRelAddr()
        if self.excycles == 2:
            self.excycles -= 1


def runs(stem):
    real = paths.linked(stem)
    paths.MPU = cycles.MPU = FixedBranch
    try:
        fixed = paths.linked(stem)
    finally:
        paths.MPU = cycles.MPU = MPU
    assert real.keys() == fixed.keys()
    for key, (clocks, state) in real.items():
        assert state == fixed[key][1] and clocks >= fixed[key][0]
    return {k: (n, state, n-fixed[k][0]) for k, (n, state) in real.items()}


def launch(stem):
    """Stop before the tail jump in the selected image, after all home changes."""
    listing = stem.with_suffix('.asm').read_text()
    data = stem.with_suffix('.xex').read_bytes()
    origin, last = struct.unpack_from('<HH', data, 2)
    ram = bytearray(65536)
    ram[origin:last+1] = data[6:6+last-origin+1]
    body, _ = procedure(listing, 'PLAY.Jump')
    entry = int(body[1:5], 16)
    stop = int(re.search(r'JMP.A proc_PLAY_MoveAcross +; \$([0-9A-F]{4})', body)[1], 16)
    load = re.search(r'LDA.A global_PLAY_robot\+2 +; \$[0-9A-F]+: AD (\w\w) (\w\w)', body)
    y = int(load[2]+load[1], 16)
    cpu = MPU(memory=ram, pc=entry)
    totals = []
    for z in range(256):
        cpu.pc, cpu.sp, cpu.p = entry, 255, 0x30
        cpu.a, cpu.x, cpu.y = 7, 31, 0
        cpu.processorCycles = 0
        ram[y], ram[y+1], ram[y+7], ram[y+8] = z, 0, 2, 31
        for _ in range(100):
            if cpu.pc == stop:
                break
            assert ram[cpu.pc] != 0x20
            cpu.step()
        assert cpu.pc == stop and cpu.sp == 255
        assert (ram[y], ram[y+1], ram[y+7], ram[y+8]) == (z, 0, 2, 30)
        totals.append(cpu.processorCycles)
    assert len(set(totals)) == 1
    return totals[0]


def frames(exe, stem):
    output = subprocess.check_output([exe, '--exact', 'paired_frames', '--nocapture'],
                                     env={**os.environ, 'IMAGE': str(stem)}, text=True)
    found = re.findall(r'actors_added=(true|false) logic=(\d+) draw=(\d+) peak=(\d+)', output)
    assert len(found) == (1 if stem.name == 'robot-full' else 2)
    for actors, logic, drawing, peak in found:
        yield dict(actors=actors, logic=int(logic), drawing=int(drawing),
                   total=int(logic)+int(drawing), peak=int(peak))


def report(work, out, exe):
    # Both reused probes instantiate py65.MPU. Use the same DEC absolute
    # timing as the instruction walk and the private comparison sweep.
    MPU.cycletime[0xce] = 6
    frame_rows, path_rows = [], []
    for case, goal in product(('robot-standalone', 'robot-full'), ('O2', 'O3', 'Os')):
        for build in 'ABC':
            stem = work / build / goal / case
            info = dict(case=case, goal=goal, build=build)
            clocks = launch(stem)
            if build == 'A':
                control = clocks
            if build == 'C':
                assert clocks < control
            for record in frames(exe, stem):
                if case == 'robot-standalone':
                    limits = (435000, 540000, 17300) if record['actors'] == 'true' else (365000, 130000, 9000)
                    assert all(record[name] <= limit for name, limit in
                               zip(('logic', 'drawing', 'peak'), limits))
                frame_rows.append({**info, **record, 'launch': clocks})
            result = runs(stem)
            if build == 'A':
                baseline = result
                continue
            assert baseline.keys() == result.keys()
            groups = defaultdict(list)
            for key, (n, state, pages) in result.items():
                reference, expected, old_pages = baseline[key]
                assert state == expected, (stem, key)
                groups[key[0]].append((reference, n, n-reference, pages-old_pages, n-reference-pages+old_pages))
            for routine, pairs in sorted(groups.items()):
                old, new, delta, pages, fixed = zip(*pairs)
                path_rows.append(dict(**info, routine=routine, paths=len(pairs),
                                      old_min=min(old), old_max=max(old), new_min=min(new),
                                      new_max=max(new), delta_min=min(delta), delta_max=max(delta),
                                      branch_pages_min=min(pages), branch_pages_max=max(pages),
                                      fixed_delta_min=min(fixed), fixed_delta_max=max(fixed)))
    write(out / 'frames.csv', frame_rows)
    write(out / 'paths.csv', path_rows)


if __name__ == '__main__':
    assert __debug__
    report(*map(Path, sys.argv[1:]))
