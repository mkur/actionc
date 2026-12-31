"""Separate process timings for a regular Estimated release CLI."""
from pathlib import Path
import os
import resource
import subprocess as sp
import sys
import tempfile
import time
from report import CASES, controls, save


def measure(binary, captures, dest):
    hashes = controls(captures)
    rows = []
    with tempfile.TemporaryDirectory() as work:
        for case in CASES:
            tn = case == 'tn-standalone'
            args = [binary, '--mode', 'mir6502', '--runtime', 'standalone', '--origin',
                    '0x2C00' if tn else '0x3000', '-O2']
            if not tn:
                for directory in ('build/mr-robot/original', 'samples/mr-robot/atari',
                                  'build/mr-robot/graphics'):
                    args.extend(['--module-path', directory])
            args.append('samples/tn/modern/TN.ACT' if tn else 'samples/mr-robot/main.act')
            expected = (captures / 'Forecast/O2' / case / 'xex').read_bytes()
            for i in range(4):
                output = Path(work) / f'{case}{i}.xex'
                command = [*args, '-o', output]
                env = {k: v for k, v in os.environ.items() if not k.startswith('ACTIONC_')}
                def cpu():
                    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
                    return usage.ru_stime + usage.ru_utime
                start = cpu()
                then = time.perf_counter_ns()
                sp.run(command, env=env, check=True)
                elapsed = (time.perf_counter_ns()-then)//1000
                cycles = round(1e6*(cpu()-start))
                if output.read_bytes() != expected:
                    raise ValueError(f'changed CLI output for {case}')
                if i:
                    rows.append(dict(name=case, round=i, hash=hashes[case], wall_us=elapsed, cpu_us=cycles))
    save(dest, rows)


if __name__ == '__main__':
    measure(*map(Path, sys.argv[1:]))
