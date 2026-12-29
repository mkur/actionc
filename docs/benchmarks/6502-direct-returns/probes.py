"""Measure selected Main through RTS at the actual linked origin on NMOS 6502."""
from pathlib import Path
import csv
import re
import struct
import subprocess
import sys
import tempfile

from py65.devices.mpu6502 import MPU
from py65.disassembler import Disassembler

assert __debug__
work = Path(sys.argv[1])
writer = csv.writer(sys.stdout, lineterminator='\n')
writer.writerow(['probe', 'runtime', 'build', 'start', 'main_bytes', 'segment_bytes',
                 'cycles_3', 'cycles_9', 'cycles_other_min', 'cycles_other_max',
                 'writes_a0', 'instructions'])
for probe, body, relation in [
    ('byte', 'BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)', '=3'),
    ('enum', 'Color FUNC Pick(BYTE x) IF x=3 THEN RETURN(Color.Red) FI RETURN(Color.Blue)', '=Color.Red'),
    ('boolean', 'BYTE FUNC Pick(BYTE x) RETURN(x=3 OR x=9)', '#0'),
    ('overwrite', 'BYTE FUNC Pick(BYTE x) RETURN(x=3 OR x=9)', '#0'),
    ('through-call', 'BYTE FUNC Pick(BYTE x) RETURN(x=3 OR x=9)', '#0'),
]:
    boolean = probe not in ('byte', 'enum')
    overwrite = probe in ('overwrite', 'through-call')
    extra = 'PROC Pass() seen=9 RETURN' if probe == 'through-call' else ''
    suffix = ('Pass() ' if extra else '') + ('slot=77' if overwrite else '')
    source = f'''TYPE Color=ENUM [Red=3 Blue=9]
BYTE raw=$600,result=$601,slot=$A0,seen=$602
{body}
{extra}
PROC Main()
  IF Pick(raw){relation} THEN result=5 FI
  {suffix}
RETURN
'''
    for runtime in ['cart', 'standalone']:
        for build in ['call', 'A', 'B', 'C']:
            with tempfile.TemporaryDirectory(dir=work) as tmp:
                act, listing, xex = [Path(tmp) / ('pick.'+ext) for ext in ['act', 'asm', 'xex']]
                act.write_text(source)
                if build == 'call':
                    entry = int(subprocess.check_output([work / 'control', act, runtime, xex]))
                else:
                    subprocess.run([work / build / 'actionc', '--mode', 'mir6502', '--runtime',
                                    runtime, '--origin', '0x3000', '-O2', '--listing', listing,
                                    '-o', xex, act], check=True)
                    asm = listing.read_text()
                    entry = int(re.search(r'PROC Main \$([A-F0-9]+)', asm)[1], 16)
                    assert 'PROC Pick ' in asm
                data = xex.read_bytes()
            start, end = struct.unpack_from('<HH', data, 2)
            ram = [0]*65536
            ram[start:end+1] = data[6:6+end-start+1]
            dis = Disassembler(MPU(memory=ram))
            pc, code = entry, []
            while pc <= end:
                size, instruction = dis.instruction_at(pc)
                code.append(instruction)
                pc += size
            assert pc == end+1 and code[-1] == 'RTS'
            cycles = []
            for x in range(256):
                ram[0x600:0x603] = [x, 0xcc, 0]
                ram[0xa0] = 0xaa
                cpu = MPU(memory=ram, pc=entry)
                sp = cpu.sp
                cpu.stPushWord(0x1fff)
                for _ in range(200):
                    cpu.step()
                    if cpu.pc == 0x2000:
                        break
                assert cpu.pc == 0x2000 and cpu.sp == sp
                taken = (x in (3, 9)) if boolean else (x == 3)
                expected = int(taken) if boolean else (3 if taken else 9)
                assert ram[0x600:0x603] == [x, 5 if taken else 0xcc, 9 if extra else 0]
                assert ram[0xa0] == (77 if overwrite else expected), (probe, runtime, x, build)
                cycles.append(cpu.processorCycles)
            others = [v for i, v in enumerate(cycles) if i not in (3, 9)]
            writer.writerow([probe, runtime, build, f'${entry:04X}', end-entry+1, end-start+1,
                             cycles[3], cycles[9], min(others), max(others),
                             code.count('STA $a0'), ' | '.join(code)])
