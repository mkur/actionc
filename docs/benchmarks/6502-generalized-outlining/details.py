"""Measure selection on the exact same inputs as the size matrix."""
from concurrent.futures import ThreadPoolExecutor
import csv
import json
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(sys.argv[1]).resolve()
here = Path(__file__).parent
rows = list(csv.DictReader((here.parent / '6502-constant-scaling/images.csv').open()))
for runtime in ('cart', 'standalone'):
    rows.append(dict(case=f'tndbg-{runtime}', source='samples/tn/modern/TNDBG.ACT', origin='0x2C00'))


def run(row):
    case = row['case']
    args = ['--module-path', 'samples/mr-robot/practice'] if case.startswith('robot-') else []
    stem = root / 'final-Os' / case
    with tempfile.TemporaryDirectory() as work:
        trace = Path(work) / 'trace'
        output = subprocess.run([root / 'final/actionc-emit', '--profile', 'modern',
                                 '--backend', 'mir6502', '--runtime', case.rsplit('-', 1)[1],
                                 '-Os', '--origin', row['origin'], *args, '--emit-map',
                                 '--trace-mir6502', trace, '--trace-routine', 'r0',
                                 '--trace-max-bytes', '134217728', row['source']],
                                check=True, stdout=subprocess.PIPE)
        assert output.stdout == stem.with_suffix('.map').read_bytes(), case
        manifest = json.loads((trace / 'manifest.json').read_text())
        small = json.loads((stem / 'manifest.json').read_text())
        for field in ('work', 'output_identity', 'output_sizes'):
            assert manifest[field] == small[field], (case, field)
        details = {}
        with (trace / 'events.jsonl').open() as events:
            for line in events:
                if 'outline-' not in line and 'address-outlining' not in line:
                    continue
                event = json.loads(line)
                data = event['data']
                kind = event['kind']
                if kind in ('outline-sharing', 'outline-discovery') or data.get('selector') == 'address-outlining':
                    assert kind not in details, (case, kind)
                    details[kind] = data
        assert manifest['status'] == 'complete', case
        (root / f'{case}.json').write_text(json.dumps(details))
        print(case, details.get('goal-comparison', {}).get('reason', 'no trial'), flush=True)


with ThreadPoolExecutor(2) as pool:
    list(pool.map(run, rows))
