"""Measure the instrumented compiler from the disposable checkout."""
import csv
import hashlib
import os
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

work = Path.cwd().parent
binary = work / 'target/release/actionc'
if not binary.is_file() or 'STACK_AUDIT' not in Path('src/mir6502/outline.rs').read_text():
    raise SystemExit('Run from the instrumented archive after building actionc')
rows = list(csv.DictReader(Path('docs/benchmarks/6502-constant-scaling/images.csv').open()))
for rt in ['cart', 'standalone']:
    rows.append(dict(case=f'tndbg-{rt}', source='samples/tn/modern/TNDBG.ACT', origin='0x2C00'))
for mode in ['base', 'observable', 'later', 'both', 'ceiling']:
    (work / mode).mkdir(exist_ok=True)


def measure(item):
    row, mode = item
    case, source = row['case'], row['source']
    rt = case.rsplit('-', 1)[1]
    origin = int(row['origin'], 16)
    out = work / mode / case
    obj, asm = out.with_suffix('.xex'), out.with_suffix('.asm')

    def compile_at(address, dest, flags):
        args = [binary, '--mode', 'mir6502', '--runtime', rt, '-Os', '--origin', hex(address)]
        if case.startswith('robot-'):
            args.extend(['--module-path', 'samples/mr-robot/practice'])
        return subprocess.run([*args, '-o', dest, *flags, source],
                              env=dict(os.environ, STACK_AUDIT=mode),
                              stderr=subprocess.PIPE, text=True)

    res = compile_at(origin, obj, ['--listing', asm])
    out.with_suffix('.log').write_text(res.stderr)
    assert res.returncode == 0, (case, mode, res.stderr)
    text = asm.read_text()
    image = obj.read_bytes()
    count = text.count('JSR.A proc_ACTIONC_OUTLINE_Scale2')
    buf = ''
    if case.startswith('tn'):
        ix = int(text.split('global_buffer:\n')[1].split('; $')[1][:4], 16) - origin + 6
        buf = f'{int.from_bytes(image[ix:ix+2], "little"):04X}'
        if mode == 'both':
            for addr in [origin, origin + 512]:
                expected = obj
                if addr != origin:
                    expected = out.with_suffix('.fresh')
                    compile_at(addr, expected, []).check_returncode()
                relocated = text.replace(f'ACTIONC_ORIGIN = ${origin:04X}', f'ACTIONC_ORIGIN = ${addr:04X}')
                for nl in ['\n', '\r\n']:
                    src, dst = out.with_suffix('.mads.asm'), out.with_suffix('.mads.xex')
                    src.write_bytes(relocated.replace('\n', nl).encode())
                    dst.unlink(missing_ok=True)
                    subprocess.run([os.environ.get('ACTIONC_MADS', 'mads'), src, '-s', f'-o:{dst}'], check=True)
                    assert dst.read_bytes() == expected.read_bytes(), (case, addr, repr(nl))
    print(case, mode, len(image), count, buf, flush=True)
    return [case, mode, len(image), count, buf, hashlib.sha256(image).hexdigest()]


tn = [r for r in rows if r['case'].startswith('tn')]
others = [r for r in rows if not r['case'].startswith('tn')]
jobs = [(r, m) for m in ['base', 'observable', 'later', 'both', 'ceiling'] for r in tn]
jobs.extend((r, m) for r in others for m in ['base', 'both'])
with ThreadPoolExecutor(4) as pool, (work/'images.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow(['case', 'mode', 'xex_bytes', 'helper_calls', 'buffer', 'sha256'])
    for result in pool.map(measure, jobs):
        writer.writerow(result)
        stream.flush()
