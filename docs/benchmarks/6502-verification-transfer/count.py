"""Log real verifier calls and the first verification inherited in each selector."""
import csv
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-emission-study'))
from run import PRIMARY, corpus


def collect(directory, references, case, spec, writer):
    image = directory / (case + '.xex')
    cmd = [directory/'actionc', '--mode', 'mir6502', '--runtime', spec['runtime'],
           '--origin', spec['origin'], '-o', image]
    if spec['program'] == 'robot':
        cmd.extend(['--module-path', 'samples/mr-robot/practice'])
    p = subprocess.run([*cmd, spec['source']], capture_output=True, text=True)
    if p.returncode:
        raise RuntimeError(p.stderr)
    assert image.read_bytes() == (references/case/'release-ref0/image.xex').read_bytes()
    trial = 0
    family = role = ''
    recheck = False
    for line in p.stderr.splitlines():
        if not line.startswith('audit '):
            continue
        _, event, *args = line.split()
        if event == 'trial':
            trial += 1
        elif event == 'start':
            assert not family
            family, = args
        elif event == 'end':
            assert family
            family = ''
        elif event == 'role':
            role, = args
        elif event == 'inherited':
            assert family
            recheck = 'RECHECK_INHERITED' in os.environ
            writer.writerow([case, trial, family, 'baseline', event, 'PreEmission', 'true',
                             int(spec['origin'], 16)])
        elif event == 'call':
            if recheck:
                assert args == ['PreEmission', 'true', str(int(spec['origin'], 16))]
                recheck = False
            else:
                writer.writerow([case, trial if family else '', family,
                                 role if family else '', event, *args])
            role = ''
        else:
            raise ValueError(line)
    assert trial and not family and not recheck


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    directory, references = map(Path, sys.argv[1:3])
    cases = corpus()
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'trial', 'selector', 'role', 'event', 'phase', 'bound', 'origin'])
    for name in (cases if '--all' in sys.argv else PRIMARY):
        collect(directory, references, name, cases[name], writer)
