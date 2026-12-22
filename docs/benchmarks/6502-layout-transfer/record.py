"""Collect diagnostic ledgers or per-routine reports from fresh CLI processes."""
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-emission-study'))
from run import corpus


def collect(directory, references, case, spec, report):
    image = directory / (case + '.xex')
    cmd = [directory/'actionc', '--mode', 'mir6502', '--runtime', spec['runtime'],
           '--origin', spec['origin'], '-o', image]
    if spec['program'] == 'robot':
        cmd.extend(['--module-path', 'samples/mr-robot/practice'])
    env = dict(os.environ, ACTIONC_MIR6502_PEEPHOLES='per-routine' if report else 'off')
    p = subprocess.run([*cmd, spec['source']], capture_output=True, env=env)
    if p.returncode:
        raise RuntimeError(p.stderr.decode())
    assert image.read_bytes() == (references/case/'release-ref0/image.xex').read_bytes()
    suffix = '.report' if report else '.recheck' if 'RECHECK_LAYOUT' in env else '.audit'
    (directory / (case + suffix)).write_bytes(p.stderr)
    print(case, suffix, flush=True)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    directory, references = map(Path, sys.argv[1:3])
    for name, spec in corpus().items():
        collect(directory, references, name, spec, '--report' in sys.argv)
