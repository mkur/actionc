"""Count actual requested groups and separate their placement work at two origins."""
from itertools import product
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from collect import write


def measure(work, name, origin, build):
    source = Path('samples/graphics/mandelbrot') / name
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        trace = Path(tmp) / 'trace'
        cmd = [work / build / 'actionc-emit', '--profile', 'modern', '--backend', 'mir6502',
               '--runtime', 'standalone', '--origin', hex(origin), '-O2',
               '--module-path', 'samples/vbxe', source, '--trace-mir6502', trace,
               '--trace-routine', 'r0', '--trace-max-bytes', '134217728', '--emit-load']
        data = subprocess.check_output(cmd)
        stats = json.loads((trace / 'manifest.json').read_text())['work']
        with (trace / 'events.jsonl').open() as stream:
            events = [json.loads(line) for line in stream if '"kind":"inline-' in line]
    groups = [e['data'] for e in events if e['kind'] == 'inline-selection']
    prices = [e['data'] for e in events if e['kind'] == 'inline-layout']
    retries = stats.get('inline_layout_trials', 0)
    if build == 'C':
        assert retries == 0
        assert all(p['branch_timing'] == 'untaken-2-taken-3' for p in prices)
        assert len(prices) == stats['inline_trials']
    return dict(sample=name, origin=f'${origin:04X}', build=build, xex=len(data),
                trials=stats['inline_trials'], placement_trials=retries,
                materializations=stats['materializations'], parameter_trials=stats.get('parameter_home_trials', 0),
                cross_call_trials=stats.get('cross_call_home_trials', 0), probes=stats['inner_emission_probes'],
                emissions=stats['emission_invocations'], prices=len(prices),
                groups=' '.join(f"{r['caller']}/{r['callee']}={r['outcome']}" for r in groups))


if __name__ == '__main__':
    assert __debug__
    work, out = map(Path, sys.argv[1:])
    cases = product(('mbfixed.act', 'mbfixed-vbxe.act'), (0x2000, 0x30eb), 'AC')
    write(out / 'helpers.csv', [measure(work, *case) for case in cases])
