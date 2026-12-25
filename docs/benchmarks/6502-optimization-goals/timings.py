"""Run the existing page-aware kernel oracles against the three public goals."""
import csv
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys

from py65.devices.mpu6502 import MPU

bench = Path(__file__).resolve().parents[1]
work, binary, target = map(lambda arg: Path(arg).resolve(), sys.argv[1:])
# replay.py and demos.py expect these directory names in this order.
variants = dict(control=('balanced', '-O2'), arithmetic=('size', '-Os'), all=('speed', '-O3'))
sources = list(csv.DictReader((bench / '6502-constant-scaling/images.csv').open()))
cases = [r for r in sources if r['case'].split('-')[0] in
         ('boing', 'lander', 'plasma', 'bobs', 'bench', 'pmg', 'music')]
deps = target / 'release/deps'
vm, = deps.glob('libactionc_vm-*.rlib')
runner = work / 'counted-loops'
subprocess.run(['rustc', '--edition=2024', '-O', '-L', f'dependency={deps}',
                '--extern', f'actionc_vm={vm}', bench / '6502-loop-layout/measure.rs',
                '-o', runner], check=True)

# The automatic group used in the exhaustive inline_scalar VM test.
source = work / 'shift.act'
source.write_text('BYTE input=$600,output=$601 BYTE FUNC ShiftMix(BYTE x) '
                  'RETURN((((((((((x LSH 5) XOR 1) RSH 5) XOR 2) LSH 5) XOR 3) RSH 5) XOR 4) LSH 5) XOR 5) '
                  'PROC Main() output=ShiftMix(input) RETURN')
rows = []


def shift(folder, flag, runtime, origin):
    obj = folder / f'shift-{runtime}.xex'
    subprocess.run([binary, '--mode', 'mir6502', flag, '--origin', hex(origin),
                    '--runtime', runtime, '-o', obj, source], check=True)
    data = obj.read_bytes()
    ram = bytearray(65536)
    ram[origin:origin+len(data)-12] = data[6:-6]
    cpu = MPU(memory=ram, pc=int.from_bytes(data[-2:], 'little'))
    cpu.sp = 0xfd
    ram[0x1fe:0x200] = b'\xff\x07'
    ram[0x600] = 0xe7
    while cpu.pc != 0x800:
        assert cpu.processorCycles < 1000
        cpu.step()
    assert cpu.sp == 255 and ram[0x601] == 0x25
    return len(data), cpu.processorCycles


for bias in (0, 128):
    run = work / f'timings-{bias}'
    base = run / 'alt'
    base.mkdir(parents=True, exist_ok=True)
    if not (run / 'vm').exists():
        (run / 'vm').symlink_to(target, target_is_directory=True)
    folders = [base / v for v in variants]
    for folder in folders:
        folder.mkdir(exist_ok=True)

    def build(row):
        case = row['case']
        origin = int(row['origin'], 16) + bias
        for folder, (name, flag) in zip(folders, variants.values()):
            obj = folder / f'{case}.xex'
            if bias == 0:
                for suffix in ('.xex', '.asm'):
                    path = obj.with_suffix(suffix)
                    path.write_bytes((work / name / path.name).read_bytes())
            else:
                subprocess.run([binary, '--mode', 'mir6502', flag, '--origin', hex(origin),
                                '--runtime', case.rsplit('-', 1)[1], '--listing', obj.with_suffix('.asm'),
                                '-o', obj, row['source']], check=True)

    with ThreadPoolExecutor(4) as pool:
        list(pool.map(build, cases))
    loops = {}
    for folder in folders:
        directory = base / (folder.name + '-loops')
        directory.mkdir(exist_ok=True)
        if not (directory / 'mir6502').exists():
            (directory / 'mir6502').symlink_to(folder, target_is_directory=True)
        subprocess.run([sys.executable, bench / '6502-loop-layout/linked.py', directory, runner], check=True)
        for row in csv.DictReader((directory / 'results.csv').open()):
            loops.setdefault((row['build'], row['kernel']), []).append(row['local_model'])
    for (rt, kernel), times in loops.items():
        rows.append([hex(0x2000+bias), rt, kernel, *times])

    subprocess.run([sys.executable, bench / '6502-word-results/replay.py',
                    run, '--alternate-origin'], check=True)
    for row in csv.DictReader((base / 'vm.csv').open()):
        name, rt = row['case'].split('-')
        rows.append([hex(0x3000+bias), rt, name+'.'+row['phase'],
                     *(int(row[v])+int(row['page_'+v]) for v in variants)])
    subprocess.run([sys.executable, bench / '6502-word-results/demos.py', base], check=True)
    for row in csv.DictReader((base / 'demos.csv').open()):
        name = row['routine']
        if name == 'DrawFrame' or name.startswith('ApplyWave'):
            bobs = name == 'DrawFrame'
            rows.append([hex((0x8000 if bobs else 0x3000)+bias),
                         'standalone' if bobs else 'cart', name, *(row[v] for v in variants)])
    for rt in ('cart', 'standalone'):
        results = [shift(folder, flag, rt, 0x3000+bias)
                   for folder, (_, flag) in zip(folders, variants.values())]
        print('ShiftMix', rt, bias, results, flush=True)
        rows.append([hex(0x3000+bias), rt, 'ShiftMix', *(r[1] for r in results)])

with (work / 'timings.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow(['origin', 'runtime', 'workload', 'balanced', 'size', 'speed'])
    writer.writerows(rows)
