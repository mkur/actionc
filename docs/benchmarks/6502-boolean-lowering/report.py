"""Combine measurements, checking every retained image against its input and result controls."""
import csv
from hashlib import sha256
import json
from pathlib import Path
import re
from statistics import median
import sys

from images import CASES, inputs, write

HERE = Path(__file__).resolve().parent


def read(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def counters(stem):
    text = stem.with_suffix('.log').read_text()
    counts = dict(re.findall(r'^    (boolean-[a-z-]+): (\d+)$', text, re.M))
    stats = json.loads(stem.with_suffix('.json').read_text())
    row = {name.replace('-', '_'): int(counts.get('boolean-' + name, 0))
           for name in ('return-candidate', 'return-selected', 'return-leaves',
                        'value-candidate', 'value-selected', 'value-leaves',
                        'branch-selected', 'branch-leaves', 'value-blocked-shape')}
    assert row['value_candidate'] == (row['branch_selected'] + row['value_selected']
                                      + row['value_blocked_shape'])
    for name in ('prefix_miss_private', 'inline_replay_materializations', 'inline_winner_reuses'):
        row[name] = stats.get(name, 0)
    return row


def main(work, output):
    assert __debug__
    output.mkdir(exist_ok=True)
    assert inputs(work) == read(work / 'inputs.csv')
    assert sorted(inputs(work), key=lambda x: x['path']) == sorted(
        read(HERE.parent / '6502-bounded-selection/inputs.csv'), key=lambda x: x['path'])
    baseline = {(r['case'], r['goal']): r for r in read(HERE.parent / '6502-direct-variants/images.csv')
                if r['build'] == 'C' and r['case'] in CASES}
    assert len(baseline) == 12
    images = [row for build in 'BC' for row in read(work / build / 'images.csv')]
    rounds = [json.loads(line) for line in (work / 'rounds.jsonl').read_text().splitlines()]
    assert len(images) == 24 and len(rounds) == 96
    for row in images:
        build, case, goal = row['build'], row['case'], row['goal']
        stem = work / build / goal / case
        old = baseline[case, goal]
        original = (work / 'A' / goal / case).with_suffix('.xex').read_bytes()
        assert sha256(original).hexdigest() == old['sha256']
        image = stem.with_suffix('.xex').read_bytes()
        assert sha256(image).hexdigest() == row['sha256']
        assert len(image) == int(row['xex']) == len(original) + int(row['delta'])
        if case.startswith('tn'):
            assert image == original
        row.update(counters(stem))
        group = [r for r in rounds if (r['build'], r['case'], r['goal']) == (build, case, goal)]
        assert [r['round'] for r in group] == list(range(4))
        assert all(r['sha256'] == row['sha256'] and r['lines'] == int(old['lines']) for r in group)
        times = [r['wall_s'] for r in group[1:]]
        seconds = median(times)
        margin = None
        if case.startswith('robot-'):
            listing = stem.with_suffix('.asm').read_text()
            offset = re.search(r'global_MACHINE_bitmap = ACTIONC_ORIGIN \+ \$([\dA-F]+)', listing)
            margin = 0x9800 - (0x3000 + int(offset[1], 16) + 128)
            assert margin >= 0
        row.update(font_margin=margin, lines=old['lines'], seconds=round(seconds, 3),
                   lines_per_s=round(int(old['lines']) / seconds, 1))
        print(case, goal, build, row['seconds'], row['lines_per_s'], margin, flush=True)
    decisions = [row for build in 'BC' for row in read(work / build / 'decisions.csv')]
    assert len(decisions) == 36
    for i in range(0, len(decisions), 3):
        group = decisions[i:i+3]
        assert [r['caller'] for r in group] == ['30', '34', '37']
        assert all(r['callee'] == '29' for r in group)
    write(output / 'images.csv', images)
    write(output / 'decisions.csv', decisions)
    write(output / 'rounds.csv', [{k: v for k, v in r.items() if k != 'sha256'} for r in rounds])


if __name__ == '__main__':
    main(Path(sys.argv[1]), Path(sys.argv[2]))
