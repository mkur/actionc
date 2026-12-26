"""Measure the same sources, goals and runtimes with each isolated probe."""
from concurrent.futures import ThreadPoolExecutor
import os
import subprocess
import sys
from collect import matrix, extras, options, work
from focused import cases


def trial(job):
    mode, row, goal = job
    env = {k:v for k,v in os.environ.items() if not k.startswith('AUDIT_')}
    name = row['case']
    dest = work / (mode + '-' + goal)
    dest.mkdir(exist_ok=True)
    s = dest / name
    # In a reproduction all switches are in the same instrumented executable.
    binary = work / 'read/actionc'
    if mode in ('both','reload'):
        env.update(AUDIT_PROC='FormatDirectoryRow', AUDIT_MOVE=mode)
    if mode == 'read':
        env.update(AUDIT_READ='1')
    if goal == 'Os' and name.endswith('-cart'):
        if name.startswith('tn'):
            env.update(AUDIT_PROC='FormatDirectoryRow', AUDIT_TRACE='1')
        if name.startswith(('different','write')):
            env.update(AUDIT_PROC='Transform', AUDIT_TRACE='1')
    with s.with_suffix('.log').open('wb') as log:
        subprocess.run([binary, '--mode','mir6502', *options(row,goal), '--listing',s.with_suffix('.asm'),
                        '-o',s.with_suffix('.xex'),row['source']],check=True,env=env,stderr=log)
    if mode in ('both','reload'):
        assert f'counterfactual {mode} at 2 sites' in s.with_suffix('.log').read_text(), name
    print(name,mode,goal,len(s.with_suffix('.xex').read_bytes()),flush=True)


if __name__ == '__main__':
    tn = [r for r in matrix if r['case'].startswith('tn')]
    tests = []
    small = list(cases())
    for mode in sys.argv[2:]:
        assert mode in ('check','read','both','reload')
        if mode == 'check':
            tests += [(mode,r,'Os') for r in tn + small if r['case'].startswith(('tn','different','write'))]
        else:
            for goal in ('Os','O2','O3'):
                sample = (matrix + extras + small if goal=='Os' else matrix) if mode=='read' else tn
                tests += [(mode,r,goal) for r in sample]
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(trial,tests))
