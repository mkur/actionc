"""Collect inline attempts from the same binaries as the listing builds."""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / '6502-boolean-lowering'))
from images import jobs


def decisions(job):
    work, build, case, goal, args = job
    for flag in ['--listing', '-o']:
        idx = args.index(flag)
        del args[idx:idx+2]
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        trace = Path(tmp) / 'trace'
        cmd = [work / build / 'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
               *args[2:], '--trace-mir6502', trace, '--trace-routine', 'r0',
               '--trace-max-bytes', '134217728', '--emit-load']
        assert subprocess.check_output(cmd) == (work / build / goal / (case+'.xex')).read_bytes()
        events = []
        with (trace / 'events.jsonl').open() as stream:
            for line in stream:
                if '"kind":"inline-' not in line and '"kind":"goal-comparison"' not in line:
                    continue
                event = json.loads(line)
                if event['kind'] == 'goal-comparison' and event['data']['selector'] != 'inline':
                    continue
                events.append(event)
        assert sum(e['kind'] == 'inline-selection' for e in events) == 3
        return dict(case=case, goal=goal, build=build, events=events)


if __name__ == '__main__':
    work, build = Path(sys.argv[1]), sys.argv[2]
    assert __debug__ and build in ('A','B','C')
    with ThreadPoolExecutor(2) as pool, (work / (build+'-decisions.jsonl')).open('w') as stream:
        for record in pool.map(decisions, [(work, build, *j) for j in jobs(work)
                               if j[0] in ('robot-full','robot-standalone') and (build != 'A' or j[1] == 'O2')]):
            print(json.dumps(record), file=stream, flush=True)
