"""Exercise the selected compiler policy on complete XEX files. Requires MADS and py65."""
from pathlib import Path
import subprocess
import sys
import tempfile

from py65.devices.mpu6502 import MPU
from probe import rectangle


def build(cli, mode, source, dest, origin='3000'):
    listing, image = dest.with_suffix('.asm'), dest.with_suffix('.xex')
    subprocess.run([cli, '--mode', 'mir6502', '--runtime', mode, '--origin', '0x'+origin,
                    '--listing', listing, '-o', image, source], check=True)
    return listing.read_text(), image


def check_rectangle(cli, mode, out):
    source = Path(__file__).with_name('rectangle.act')
    text, image = build(cli, mode, source, out / 'rectangle')
    rectangle(image)
    assert image.stat().st_size == 299
    assert text.count('JSR.A proc_actionc_MultBShift3 ') == 8
    assert text.count('Runtime binding: MultBShift3 ') == 1
    assert text.count('ACTIONC_ORIGIN = $3000') == 1
    for origin in ('3000', '41C7'):
        reference = image if origin == '3000' else build(cli, mode, source, out / 'moved', origin)[1]
        moved = text.replace('ACTIONC_ORIGIN = $3000', 'ACTIONC_ORIGIN = $'+origin)
        for newline in ('\n', '\r\n'):
            asm = out / 'check.asm'
            asm.write_bytes(moved.replace('\n', newline).encode())
            xex = out / 'check.xex'
            subprocess.run(['mads', asm, '-s', '-o:'+str(xex)], check=True)
            assert xex.read_bytes() == reference.read_bytes()


def check_group(cli, mode, out, q):
    factors = [(1 + (1 << p)) << q for p in range(1, 8-q)]
    # At least four sites to pay for generated MultB in cartridge builds.
    inputs = [factors[i % len(factors)] for i in range(max(4, len(factors)))]
    stores = ','.join(f'w{i}=${0x610+2*i:X}' for i in range(len(inputs)))
    lines = [f'BYTE a=$600 CARD {stores}', 'PROC Main()']
    for i, k in enumerate(inputs):
        rhs = f'CARD(a)*{k}' if i % 2 == 0 else f'{k}*CARD(a)'
        lines.append(f'w{i}={rhs}')
    source = out / 'factors.act'
    source.write_text('\n'.join([*lines, 'RETURN', '']))
    text, image = build(cli, mode, source, out / 'group')
    helper = f'MultBShift{q}' if q <= 3 else 'MultB'
    assert text.count('Runtime binding: MultB') == 1
    assert text.count(f'JSR.A proc_actionc_{helper} ') == len(inputs)
    data = image.read_bytes()
    assert data[:4] == b'\xff\xff\x00\x30' and data[-2:] == b'\x00\x30'
    ram = bytearray(65536)
    ram[0x1fe:0x200] = b'\xff\x1f'
    ram[0x3000:0x3000+len(data)-12] = data[6:-6]
    cpu = MPU(memory=ram)
    for carry in (0, cpu.CARRY):
        for a in range(256):
            ram[0x600] = a
            ram[0x60f:0x621] = b'\xa5' * 18
            cpu.pc, cpu.p, cpu.sp = 0x3000, cpu.UNUSED | carry, 0xfd
            start = cpu.processorCycles
            while cpu.pc != 0x2000:
                cpu.step()
                assert cpu.processorCycles-start < 3500
            expected = b''.join((a*k).to_bytes(2, 'little') for k in inputs)
            assert ram[0x610:0x610+len(expected)] == expected
            assert ram[0x60f] == ram[0x610+len(expected)] == 0xa5 and cpu.sp == 0xff
    print(mode, helper, factors, len(data))


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions required')
    for provider in ('cart', 'standalone'):
        with tempfile.TemporaryDirectory() as folder:
            check_rectangle(sys.argv[1], provider, Path(folder))
            for shift in range(7):
                check_group(sys.argv[1], provider, Path(folder), shift)
