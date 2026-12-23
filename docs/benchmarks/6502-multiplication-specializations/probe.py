"""Measure the shared two-bit multiplier on slice 3 listings. See README.md."""
from collections import Counter
from pathlib import Path
import re
import sys
from py65.devices.mpu6502 import MPU

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / '6502-codegen-refresh'))
import trials


def factors(k):
    if not 0 < k <= 255 or k.bit_count() != 2:
        return None
    q = (k & -k).bit_length() - 1
    p = k.bit_length() - 1 - q
    assert 1 <= p <= 7 - q and ((1 << p) + 1) << q == k
    return p, q


def body(q):
    # STA $82, LDY #0, STY $83, ASL, ROL $83, DEX, BNE, ADC $82, BCC, INC $83
    return bytes.fromhex('85 82 a0 00 84 83 0a 26 83 ca d0 fa 65 82 90 02 e6 83' +
                         ' 0a 26 83' * q + ' a6 83 60')


def exhaust():
    valid = [k for k in range(256) if factors(k)]
    assert len(valid) == 28
    ram = bytearray(65536)
    cpu = MPU(memory=ram)
    ram[0x1fe:0x200] = b'\xff\x1f'
    print('factor,p,q,bytes,normal_min,normal_max,crossing_min,crossing_max')
    for k in valid:
        p, q = factors(k)
        routine = body(q)
        assert len(routine) == 21 + 3*q
        bounds = []
        for pc in (0x6000, 0x60f6):
            ram[pc:pc+len(routine)] = routine
            cycles = []
            for flags in (0, cpu.CARRY | cpu.NEGATIVE | cpu.ZERO | cpu.OVERFLOW):
                for n in range(256):
                    ram[0x80:0x8a] = b'\x5a' * 10
                    cpu.pc, cpu.sp, cpu.a, cpu.x, cpu.y = pc, 0xfd, n, p, 73
                    cpu.p = cpu.UNUSED | flags
                    start = cpu.processorCycles
                    while cpu.pc != 0x2000:
                        cpu.step()
                        assert cpu.processorCycles - start < 200
                    cycles.append(cpu.processorCycles - start)
                    assert cpu.sp == 0xff and cpu.a + 256*cpu.x == n*k
                    assert ram[0x80:0x82] + ram[0x84:0x8a] == b'\x5a' * 8
            bounds.extend([min(cycles), max(cycles)])
        print(k, p, q, len(routine), *bounds, sep=',')


def change(text):
    # Only for a known compiler output. Never infer legality from the listing.
    call = 'JSR.A proc_actionc_MultB '
    pairs = re.compile(r'^        LDX #\$([0-9A-F]{2}) .*\n(        JSR\.A proc_actionc_MultB )', re.M)
    literals = [int(m[1], 16) for m in pairs.finditer(text)]
    if not literals or len(literals) != text.count(call) or not all(map(factors, literals)):
        return None
    shifts = {factors(k)[1] for k in literals}
    if len(shifts) != 1 or max(shifts) > 3:
        return None
    q, = shifts
    text = pairs.sub(lambda m: f'        LDX #${factors(int(m[1], 16))[0]:02X}\n{m[2]}', text)
    start, rest = text.split('proc_actionc_MultB:\n')
    end = '; ===== END PROC ACTION.RUNTIME.ACTIONC::MultB'
    old, tail = rest.split(end)
    assert 'ROR.Z $86' in old
    data = ','.join(f'${n:02X}' for n in body(q))
    return start + 'proc_actionc_MultB:\n        .byte ' + data + '\n' + end + tail, Counter(literals)


def rectangle(path):
    data = path.read_bytes()
    assert data[:4] == b'\xff\xff\x00\x30' and data[-2:] == b'\x00\x30'
    ram = bytearray(65536)
    ram[0x3000:0x3000+len(data)-12] = data[6:-6]
    cpu = MPU(memory=ram)
    ram[0x1fe:0x200] = b'\xff\x1f'
    for i in range(256):
        x, y, right, bottom = i, i ^ 0x55, 255-i, i ^ 0xaa
        ram[0x600:0x604] = bytes([x, y, right, bottom])
        ram[0x60f:0x621] = b'\xa5' * 18
        cpu.pc, cpu.sp, cpu.p = 0x3000, 0xfd, cpu.UNUSED
        start = cpu.processorCycles
        while cpu.pc != 0x2000:
            cpu.step()
            assert cpu.processorCycles - start < 3000
        pairs = [(x, y), (right, y), (x, bottom), (right, bottom)]
        expected = [b*40+a for a, b in pairs] + [a*24+b for a, b in pairs]
        assert [int.from_bytes(ram[j:j+2], 'little') for j in range(0x610, 0x620, 2)] == expected
        assert cpu.sp == 0xff and ram[0x60f] == ram[0x620] == 0xa5
    print(path.name, len(data), cpu.processorCycles / 256)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions required')
    if len(sys.argv) == 1:
        exhaust()
    else:
        trials.base, trials.out, program = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
        trials.out.mkdir(parents=True)
        for mode in ('cart', 'standalone'):
            case = program + '-' + mode
            original = (trials.base / (case + '.asm')).read_text()
            trials.assemble(case, 'control', original)
            modified, counts = change(original)
            assert counts == ({40: 7, 24: 1} if program == 'robot' else {40: 4, 24: 4})
            trials.assemble(case, 'shared', modified)
            if program == 'rectangle':
                for name in ('control', 'shared'):
                    rectangle(trials.out / name / (case + '.xex'))
                continue
            assert change((trials.base / ('lander-' + mode + '.asm')).read_text()) is None
