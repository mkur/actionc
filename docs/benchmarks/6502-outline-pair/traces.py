"""Use fresh trace directories. Inspect the two cartridge builds without patching events."""
import json
import os
import subprocess
from run import compiler, work

for case in ['tn-cart', 'tndbg-cart']:
    base = None
    for mode in ['base', 'pairs', 'all']:
        trace = work / f'trace-{case}-{mode}'
        if not trace.exists():
            with trace.with_suffix('.log').open('wb') as log, trace.with_suffix('.map').open('wb') as out:
                subprocess.run([str(compiler) + '-emit', '--profile', 'modern', '--backend', 'mir6502',
                                '--runtime', 'cart', '-Os', '--origin', '0x2C00', '--emit-map',
                                '--trace-mir6502', trace, '--trace-routine', 'SetWin',
                                '--trace-max-bytes', '64000000', 'samples/tn/modern/' + case[:-5].upper() + '.ACT'],
                               env=dict(os.environ, PAIR_AUDIT=mode), stderr=log, stdout=out, check=True)
        info = json.loads((trace / 'manifest.json').read_text())
        assert info['status'] == 'complete'
        assert info['output_sizes']['load_file_bytes'] == (work / mode / (case+'.xex')).stat().st_size
        counts = info['work']
        if mode == 'base':
            base = counts
        assert base == counts
        events = [json.loads(line) for line in (trace/'events.jsonl').open() if 'loop-layout-group' in line]
        assert [e['data']['outcome'] for e in events if e['kind'] == 'loop-layout-group'] == ['accepted']
        print(case, mode, info['output_sizes'], {k: counts[k] for k in (
            'materializations', 'emission_invocations', 'inner_emission_probes', 'outline_trials', 'loop_layout_trials')})
