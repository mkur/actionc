"""One serial release compile per case and goal on a POSIX host."""
import csv
from pathlib import Path
import resource
import subprocess
import sys
import time

work, binary = map(Path, sys.argv[1:])


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


with (work / 'compiler_time.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow(['case', 'goal', 'wall_seconds', 'cpu_seconds'])
    for sample, path, origin in [('tn', 'samples/tn/modern/TN.ACT', '0x2c00'),
                                 ('robot', 'samples/mr-robot/main.act', '0x3000')]:
        for rt in ('cart', 'standalone'):
            case = sample + '-' + rt
            for goal, flag in [('balanced', '-O2'), ('size', '-Os'), ('speed', '-O3')]:
                obj = work / 'single.xex'
                args = [binary, '--mode', 'mir6502', flag, '--runtime', rt, '--origin', origin, '-o', obj]
                if sample == 'robot':
                    args.extend(['--module-path', 'samples/mr-robot/practice'])
                before, start = cpu(), time.monotonic()
                subprocess.run([*args, path], check=True)
                seconds, cost = time.monotonic()-start, cpu()-before
                assert obj.read_bytes() == (work / goal / (case+'.xex')).read_bytes()
                writer.writerow([case, goal, round(seconds, 3), round(cost, 3)])
                stream.flush()
