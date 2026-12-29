"""Measure standalone linked comparisons before later selectors, using py65."""
import csv
from itertools import product
import json
from pathlib import Path
import sys

from py65.devices.mpu6502 import MPU


class Region:
    def __init__(self, path, start, stops):
        image = json.loads(path.read_bytes())
        origin = image['origin']
        self.base = bytearray(65536)
        self.base[origin:origin+len(image['bytes'])] = bytes(image['bytes'])
        starts = {b: origin + off for b, off in image['starts']}
        self.start = starts[start]
        self.stops = {starts[b]: b for b in stops}
        self.vm = MPU(memory=self.base)
        # py65 1.2.0 lists 3 for DEC absolute ($CE). NMOS takes 6.
        self.vm.cycletime = list(self.vm.cycletime)
        self.vm.cycletime[0xce] = 6

    def run(self, setup, phase=0, calls=0):
        vm = self.vm
        m = vm.memory = self.base.copy()
        vm.pc, vm.sp, vm.p = self.start, 255, 0x30
        vm.processorCycles = 0
        vm.a, vm.x, vm.y = 7, phase, 0
        for address, value in setup:
            m[address] = value
        pages = count = 0
        for _ in range(160):
            pc = vm.pc
            if pc in self.stops:
                assert vm.sp == 255 and count == calls
                return self.stops[pc], vm.processorCycles, pages
            op = m[pc]
            assert op not in (0, 0x6c)
            count += op == 0x20
            vm.step()
            pages += (op & 31) == 16 and (pc + 2) >> 8 != vm.pc >> 8
        raise AssertionError(hex(vm.pc))


def measure(work, build, case, which):
    root = work / build / ('inspection-' + case)
    caller, start, stops = {
        'climb0': (30, 0, [1, 2]), 'climb2': (30, 2, [3, 4]),
        'launch': (34, 0, [24]), 'spring': (34, 0, [8, 9, 24]),
        'borrow': (37, 5, [6]), 'walk': (37, 27, [28, 29])}[which]
    pair = [Region(root / f'{caller}-{kind}.json', start, stops) for kind in ('call', 'trial')]
    # Derive the global locations from the unchanged direct load of the stick.
    control = Region(root / '30-call.json', 0, [1, 2])
    a = control.start
    assert control.base[a] == 0xad
    stick = int.from_bytes(control.base[a+1:a+3], 'little')
    y, motion, floor = stick - 6, stick + 1, stick + 11
    if case == 'robot-full':
        assert stick == 0x4957
    if which.startswith('climb'):
        bit = 1 if start == 0 else 2
        setups = ((0, [(stick, s), (floor, x), (floor+bit, z)], 2) for x, z, s in
                  product(range(256), range(256), [0, bit]))
    elif which == 'launch':
        setups = ((p, [(y, z), (motion, 2), (motion+1, p)], 0)
                  for p, z in product(range(15, 256), range(256)))
    elif which == 'spring':
        setups = ((p, [(floor, t), (motion, 2), (motion+1, p)], 1)
                  for p, t in product(range(15), range(1, 256)) if t != 4)
    elif which == 'borrow':
        setups = ((0, [(y, z), (y+1, 1)], 0) for z in range(256))
    else:
        setups = ((0, [(floor, t)], 1) for t in range(256))
    results = {}
    for phase, setup, calls in setups:
        label = which
        if which == 'launch':
            label += '-15-22' if phase < 23 else '-23-30' if phase < 31 else '-31-255'
        if which == 'borrow':
            label += '-yes' if setup[0][1] == 0 else '-no'
        sample = []
        states = []
        for i, runner in enumerate(pair):
            dest, cycles, pages = runner.run(setup, phase, calls if i == 0 else 0)
            m = runner.vm.memory
            states.append((dest, m[y-2:y+2], m[motion:motion+2], m[stick], m[0xa0]))
            sample.append((cycles, pages))
        assert states[0] == states[1], (build, case, label, phase, setup, states)
        (old, a), (new, b) = sample
        saved = old - new
        if build == 'A' and case == 'robot-full' and which == 'launch':
            assert saved == (1 if phase < 23 else 6 if phase < 31 else -1)
            if phase == 31:
                assert (old, new) == (69, 70)
        if build == 'A' and case == 'robot-full' and which == 'borrow':
            assert old == new == (24 if setup[0][1] == 0 else 19)
        key = label, dest, old, new, a, b
        results[key] = results.get(key, 0) + 1
    if build == 'A' and case == 'robot-full' and which.startswith('climb'):
        delta = [k[2]-k[3] for k in results]
        assert (min(delta), max(delta)) == (17, 21)
    for k, n in sorted(results.items()):
        yield (build, case,*k, n)


if __name__ == '__main__':
    assert __debug__
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow('build case region exit old new old_pages new_pages executions'.split())
    for name in sys.argv[2]:
        for case in ('robot-full', 'robot-standalone'):
            for test in sys.argv[3:] or ['launch', 'spring', 'borrow', 'walk', 'climb0', 'climb2']:
                writer.writerows(measure(Path(sys.argv[1]), name, case, test))
                sys.stdout.flush()
