"""Measure prebuilt 6502 compilers serially or collect separate counter runs."""
import argparse
import csv
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from matrix import inputs, jobs

CASES = ['robot-standalone', 'robot-full', 'tn-cart', 'tn-standalone', 'allocate-cart']


def source_lines(case, args):
    if case.startswith('robot-'):
        base = Path('samples/mr-robot')
        modules = list(base.glob('*.act'))
        if case == 'robot-full':
            modules += [base / 'atari/artwork.act', Path('build/mr-robot/original/pack.act'),
                        Path('build/mr-robot/graphics/atariart.act')]
        else:
            modules += list((base / 'practice').glob('*.act'))
    elif case.startswith('tn-'):
        modules = [Path('samples/tn/modern') / name for name in ('TN.ACT', 'LIB.ACT')]
    else:
        modules = [Path(args[-1])]
    return sum(len(path.read_bytes().splitlines()) for path in modules)


def run_timed(binary, args, data):
    command = [binary, *args, '-o', data]
    start = time.perf_counter_ns()
    with subprocess.Popen(command, stdout=subprocess.DEVNULL) as child:
        _, status, usage = os.wait4(child.pid, 0)
        end = time.perf_counter_ns()
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, command)
    return dict(wall_s=(end-start)/1e9, cpu_s=round(usage.ru_utime+usage.ru_stime, 6),
                rss_kib=usage.ru_maxrss // (1024 if sys.platform == 'darwin' else 1))


def count(binary, args, data, trace):
    command = [binary, '--profile', 'modern', '--backend', 'mir6502', *args[2:],
               '--trace-mir6502', trace, '--trace-max-bytes', '0', '--emit-load']
    with data.open('wb') as stream:
        subprocess.run(command, stdout=stream, check=True)
    stats = json.loads((trace / 'manifest.json').read_text())['work']
    assert sum(v for k, v in stats.items() if k.startswith('core_entry_')) == stats['materializations']
    return stats


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('--builds', default='ABCD')
    parser.add_argument('--cases', nargs='+', default=CASES)
    parser.add_argument('--goals', nargs='+', default=['O2', 'O3', 'Os'])
    parser.add_argument('--rounds', type=int, default=3)
    parser.add_argument('--counts', action='store_true')
    parser.add_argument('--control', type=Path, help='Compare every XEX against a common control')
    parser.add_argument('--output', type=Path, required=True)
    options = parser.parse_args()
    work = options.work
    with (work / 'inputs.csv').open(newline='') as stream:
        assert inputs(work) == list(csv.DictReader(stream))
    os.environ.pop('ACTIONC_MIR6502_PEEPHOLES', None)
    tests = {(c, g): args for c, g, args in jobs(work)}
    builds = options.builds
    with options.output.open('w') as stream:
        for case in options.cases:
            for goal in options.goals:
                args = tests[case, goal].copy()
                for flag in ['--listing', '-o']:
                    index = args.index(flag)
                    del args[index:index+2]
                lines = source_lines(case, args)
                for n in range(1 if options.counts else options.rounds + 1):
                    offset = n % len(builds)
                    for build in builds[offset:] + builds[:offset]:
                        settings = args.copy()
                        if not options.counts and n == 0 and goal == 'O2':
                            settings.remove('-O2')
                        with tempfile.TemporaryDirectory(dir=work) as temporary:
                            data = Path(temporary) / 'output.xex'
                            if options.counts:
                                numbers = count(work / build / 'actionc-emit', settings, data,
                                                Path(temporary) / 'events')
                            else:
                                numbers = run_timed(work / build / 'actionc', settings, data)
                            expected = (options.control or work / build) / goal / (case + '.xex')
                            assert data.read_bytes() == expected.read_bytes(), (case, goal, build, n)
                            row = dict(case=case, goal=goal, build=build, lines=lines, round=n,
                                       sha256=sha256(data.read_bytes()).hexdigest(), **numbers)
                            print(json.dumps(row), file=stream, flush=True)


if __name__ == '__main__':
    main()
