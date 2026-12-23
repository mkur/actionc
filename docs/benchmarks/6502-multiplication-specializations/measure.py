"""Measure compiler work and warmed builds from a source root with matching sample inputs."""
from concurrent.futures import ThreadPoolExecutor
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
COUNTERS = ('materializations emission_invocations inner_emission_probes '
            'source_storage_inventory_builds core_callee_summary_builds '
            'parameter_home_trials widened_byte_product_trials widened_byte_product_resumes '
            'constant_byte_product_trials constant_byte_product_resumes').split()


def inputs():
    with (HERE.parent / '6502-byte-products/images.csv').open() as f:
        rows = {r['program']+'-'+r['runtime']: r for r in csv.DictReader(f) if r['tree'] == 'clean'}
    rows['robot-cart'] = dict(rows['robot-standalone'], runtime='cart')
    assert len(rows) == 28
    for runtime in ('cart', 'standalone'):
        rows['rectangle-'+runtime] = dict(runtime=runtime, program='rectangle',
                                         origin='0x3000', source=HERE / 'rectangle.act')
    for case, row in sorted(rows.items()):
        args = ['--runtime', row['runtime'], '--origin', row['origin']]
        if row['program'] == 'robot':
            args.extend(['--module-path', 'samples/mr-robot/practice'])
        yield case, [*args, row['source']]


def work(emit, out):
    out.mkdir(parents=True)
    def trace(item):
        case, args = item
        dest = out / case
        subprocess.run([emit, '--profile', 'modern', '--backend', 'mir6502',
                        '--trace-max-bytes', '2048', '--trace-mir6502', dest, *args],
                       check=True, stdout=subprocess.DEVNULL)
        manifest = json.loads((dest / 'manifest.json').read_text())
        return [case, manifest['output_sizes']['load_file_bytes'],
                *(manifest['work'].get(c, 0) for c in COUNTERS)]
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'bytes', *COUNTERS])
    with ThreadPoolExecutor(2) as pool:
        writer.writerows(pool.map(trace, inputs()))


def times(versions, out):
    import resource
    def cpu():
        usage = resource.getrusage(resource.RUSAGE_CHILDREN)
        return usage.ru_utime + usage.ru_stime
    out.mkdir(parents=True)
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'build', 'round', 'cpu_ms', 'wall_ms', 'sha256'])
    for case, args in inputs():
        if case not in ('bench-standalone', 'tn-cart', 'robot-standalone',
                        'rectangle-cart', 'rectangle-standalone'):
            continue
        seen = {}
        for i in range(5):
            for name, cli in (versions if i % 2 else versions[::-1]):
                path = out / (case+'-'+name+'.xex')
                c, t = cpu(), time.perf_counter()
                subprocess.run([cli, '--mode', 'mir6502', '-o', path, *args],
                               check=True, stdout=subprocess.DEVNULL)
                elapsed, used = time.perf_counter()-t, cpu()-c
                digest = hashlib.sha256(path.read_bytes()).hexdigest()
                assert seen.setdefault(name, digest) == digest
                if i:
                    writer.writerow([case, name, i, round(1000*used, 2),
                                     round(1000*elapsed, 2), digest])
                    sys.stdout.flush()


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions required')
    mode, dest, *tools = sys.argv[1:]
    if mode == 'work' and len(tools) == 1:
        work(tools[0], Path(dest))
    elif mode == 'time' and len(tools) == 3:
        times(list(zip(('baseline', 'combined', 'final'), tools)), Path(dest))
    else:
        raise SystemExit('Expected work DIR EMIT or time DIR BASELINE COMBINED FINAL')
