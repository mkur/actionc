"""Inspect the linked bytes of discarded full-game candidates with a private compiler."""
import csv
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from py65.disassembler import Disassembler
from py65.devices.mpu6502 import MPU

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / '6502-bounded-selection'))
from matrix import jobs


# Observe both bounds at the point where they are compared. Limit the dump
# to the sites and the first unrelated failing region for each caller.
OBSERVER = """
    if count > 0 || matches!((old_caller.id.0, id.0), (30, 1) | (34, 7) | (37, 5)) {
        for (form, image, starts, paths) in [
            ("call", before, &old_starts, &old),
            ("trial", after, &new_starts, &new),
        ] {
            let bounds: Vec<_> = paths.iter().map(|(e, c)|
                (e.block.map(|b| b.0), c.min, c.max)).collect();
            eprintln!("INSPECT {}", serde_json::json!({
                "form":form, "caller":old_caller.id.0, "block":id.0, "start":starts[id],
                "stops":starts.values().collect::<Vec<_>>(), "bounds":bounds,
                "bytes":image.bytes, "origin":image.origin
            }));
        }
    }
"""


def collect(work, local):
    for name in ['Cargo.toml', 'Cargo.lock', 'build.rs']:
        shutil.copy2(name, local)
    for name in ['atr', 'build_support', 'corpora', 'crates', 'embedded', 'fixtures', 'roms',
                 'runtime', 'samples', 'surveys']:
        (local / name).symlink_to(Path(name).resolve())
    shutil.copytree('src', local / 'src')
    path = Path('src/mir6502/materialize/inlining_cost.rs')
    source = path.read_text()
    marker = '        // Identical unaffected MIR regions'
    assert source.count(marker) == 1
    (local / path).write_text(source.replace(marker, OBSERVER + marker))
    target = (work / 'inspection-target').resolve()
    subprocess.run(['cargo', 'build', '--locked', '--release', '--bin', 'actionc',
                    '--target-dir', target], cwd=local, check=True)
    args = next(a for case, goal, a in jobs(work) if (case, goal) == ('robot-full', 'O3'))
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        xex = Path(tmp) / 'game.xex'
        args[args.index('-o') + 1] = xex
        args[args.index('--listing') + 1] = Path(tmp) / 'game.asm'
        run = subprocess.run([target / 'release/actionc', *args], check=True,
                             stderr=subprocess.PIPE, text=True)
        assert xex.read_bytes() == (work / 'C/O3/robot-full.xex').read_bytes()
    rows = [json.loads(line[len('INSPECT '):]) for line in run.stderr.splitlines()
            if line.startswith('INSPECT ')]
    (work / 'inspect.json').write_text(json.dumps(rows))
    assert len(rows) == 14, len(rows)


def instructions(row):
    base = row['origin']
    ram = [0] * base + row['bytes']
    dis = Disassembler(MPU(memory=ram))
    start = row['start'] + base
    stops = {base + p for p in row['stops']} - {start}
    queue, seen = [start], {}
    while queue:
        pc = queue.pop()
        if pc in seen or pc in stops:
            continue
        size, text = dis.instruction_at(pc)
        seen[pc] = text
        if ram[pc] & 0x1f == 0x10 or ram[pc] == 0x4c:
            queue.append(int(text.split('$')[1], 16))
        if ram[pc] not in (0x4c, 0x60):
            queue.append(pc + size)
        assert len(seen) < 200
    return ' | '.join(f'${pc:04X} {seen[pc]}' for pc in sorted(seen))


def ladder_cycles(row):
    """Run the two exclusive sites up to their next original block."""
    if (row['caller'], row['block']) not in [(34, 4), (37, 27)]:
        return []
    base = row['origin']
    start = base + row['start']
    stops = {base + p for p in row['stops']}
    ram = [0] * 65536
    ram[base:base + len(row['bytes'])] = row['bytes']
    if row['caller'] == 37:
        assert ram[start] == 0xad  # Walk begins with LDA floor, Jump already has A.
        floor = ram[start + 1] + 256 * ram[start + 2]
    endpoints, cycles = {}, {}
    for tile in range(256):
        if row['caller'] == 37:
            ram[floor] = tile
        ram[0xa0] = 0xcc
        cpu = MPU(memory=ram, pc=start)
        cpu.a = tile
        sp = cpu.sp
        for _ in range(40):
            cpu.step()
            if cpu.pc in stops:
                break
        ladder = tile in (22, 23)
        assert cpu.sp == sp and cpu.pc in stops and ram[0xa0] == int(ladder)
        assert endpoints.setdefault(ladder, cpu.pc) == cpu.pc
        key = tile if ladder else 0
        assert cycles.setdefault(key, cpu.processorCycles) == cpu.processorCycles
    assert endpoints[True] != endpoints[False]
    return [cycles[k] for k in (22, 23, 0)]


if __name__ == '__main__':
    assert __debug__
    work = Path(sys.argv[1])
    if '--collect' in sys.argv:
        with tempfile.TemporaryDirectory(dir=work) as local:
            collect(work, Path(local))
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['caller', 'block', 'form', 'exit_min_max', 'ladder_cycles_22_23_other',
                     'instructions'])
    for row in json.loads((work / 'inspect.json').read_text()):
        writer.writerow([row['caller'], row['block'], row['form'], row['bounds'],
                         ladder_cycles(row), instructions(row)])
