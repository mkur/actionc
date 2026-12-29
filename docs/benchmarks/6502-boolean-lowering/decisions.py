"""Record inline choices separately from serial timings. Never trace baseline A."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from images import jobs, write


def decisions(work, build):
    for case, goal, args in jobs(work):
        if case not in ('robot-full', 'robot-standalone'):
            continue
        for flag in ['--listing', '-o']:
            idx = args.index(flag)
            del args[idx:idx+2]
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            trace = Path(tmp) / 'trace'
            cmd = [work / build / 'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
                   *args[2:], '--trace-mir6502', trace, '--trace-routine', 'r0',
                   '--trace-max-bytes', '134217728', '--emit-load']
            assert subprocess.check_output(cmd) == (work / build / goal / (case+'.xex')).read_bytes()
            estimates = {}
            timing = None
            with (trace / 'events.jsonl').open() as stream:
                for line in stream:
                    if '"kind":"inline-' not in line and '"kind":"goal-comparison"' not in line:
                        continue
                    event = json.loads(line)
                    data = event['data']
                    if event['kind'] == 'goal-comparison' and data['selector'] == 'inline':
                        timing = data['timing']
                    if event['kind'] == 'inline-growth-estimate':
                        estimates[data['caller'], data['callee']] = data
                    if event['kind'] == 'inline-selection':
                        estimate = estimates.get((data['caller'], data['callee']), {})
                        row = dict(build=build, case=case, goal=goal, caller=data['caller'],
                                   callee=data['callee'], sites=estimate.get('sites'),
                                   estimate=estimate.get('estimated_growth_bytes'),
                                   allowance=estimate.get('allowance_bytes'),
                                   growth=data['growth_bytes'], timing=timing,
                                   saved=data['estimated_cycles_saved'],
                                   outcome=data['outcome'])
                        print(row, flush=True)
                        yield row
                        timing = None


if __name__ == '__main__':
    work, build = Path(sys.argv[1]), sys.argv[2]
    assert __debug__ and build in ('B', 'C')
    write(work / build / 'decisions.csv', list(decisions(work, build)))
