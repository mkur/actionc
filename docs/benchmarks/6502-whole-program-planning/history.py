"""Condense intermediate O2 releases without treating a failed VM as a zero."""
from pathlib import Path
import json
import sys

from evidence import save
from report import jobs, manifest, rows, runtime, check_work, matrix

SETTINGS = dict(B=None, C='budget', Observe='observe', Shadow='observe', Reserve='reserve',
                Joint='joint', Records='local', Local='local', Early='local',
                Priority='priority', Goal='goal', Plain=None, Copies='priority')


def changes(out):
    conflicts, proposed = [], []
    for line in (out/'trace/events.jsonl').open():
        if '"kind":"home-conflict"' in line:
            data = json.loads(line)['data']
            conflicts.append(str(data['routine']) + '=' + data['choice'])
        elif '"kind":"proposal"' in line:
            data = json.loads(line)['data']
            if data.get('outcome') == 'reserved' and data['edit'] == 'Placement':
                proposed = data['routines']
    return ' '.join(map(str, proposed)), ' '.join(conflicts)


def history(work, directory):
    builds, results, failures = [], [], []
    for label, setting in SETTINGS.items():
        folder = work / label
        source = json.loads((folder/'source.json').read_text())
        builds.append(dict(build=label, revision=source['revision'], selection=setting or 'unset',
                           compiler=source['hashes']['actionc'], emitter=source['hashes']['actionc-emit']))
        for case, goal, _ in jobs(work, False):
            out = folder/goal/case
            m = manifest(out)
            expected = setting or 'established'
            # Only the historical controls predate the policy field.
            if m.get('selection_policy', expected if label in ('B', 'C') else '').lower() != expected:
                raise ValueError(f'wrong setting in {out}')
            counts = m['work']
            check_work(counts, setting not in (None, 'observe'))
            record = next(r for r in rows(folder/'work.csv')
                          if (r['case'], r['goal']) == (case, goal))
            image = out/'xex'
            control = json.loads((work/'B'/goal/case/'input.json').read_text())
            if json.loads((out/'input.json').read_text()) != control:
                raise ValueError(f'input changed in {out}')
            status, cycles, _, _ = runtime(out, case)
            if status == 'missing':
                raise ValueError(f'missing VM run in {out}')
            proposed, conflicts = changes(out) if setting not in (None, 'observe') else ('', '')
            reasons = ' '.join(f'{k[14:]}={v}' for k, v in counts.items() if k.startswith('regional_open_'))
            results.append(dict(build=label, case=case, vm=status, xex=image.stat().st_size,
                                end=hex(int(record['occupied_end'])), sha256=matrix.digest(image),
                                cycles=' '.join(f'{k}={v}' for k, v in cycles.items()),
                                cores=counts['materializations'], solves=counts['plan_layout_solves'],
                                encodings=counts['byte_encodings'],
                                regional_predictions=counts.get('regional_predictions_checked',''),
                                placement_routines=proposed, conflicts=conflicts,
                                program_copies=counts.get('regional_program_copies',''),
                                program_bytes_min=counts.get('regional_program_bytes_min',''),
                                open_dependencies=reasons))
        for log in sorted(folder.glob('O*/*/vm.log')):
            text = log.read_text()
            if 'test result: FAILED' in text:
                failures.append(f'## {log.relative_to(work)}\n\n```text\n{text.rstrip(chr(10))}\n```\n')
    parity = []
    for pair in ('B-Observe', 'B-Shadow', 'B-Plain', 'Priority-Copies'):
        stem = work / (pair + '-measurement')
        checks = json.loads(stem.with_suffix('.json').read_text())
        records = rows(stem.with_suffix('.csv'))
        if len(checks) != 2 or len(records) != 4 or any(d['errors'] for d in checks.values()):
            raise ValueError(f'incomplete or failed comparison for {pair}')
        parity.extend(dict(pair=pair, **item) for item in records)
    save(directory/'parity.csv', parity)
    save(directory/'builds.csv', builds)
    save(directory/'stages.csv', results)
    save(directory/'observer.csv', rows(work/'B-Shadow.csv'))
    (directory/'failures.md').write_text('# Standalone VM failures\n\n' + '\n'.join(failures))


if __name__ == '__main__':
    if not __debug__:
        sys.exit('run with assertions enabled')
    history(Path(sys.argv[1]), Path(sys.argv[2]))
