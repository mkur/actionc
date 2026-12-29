"""Check the first planned standalone selection against an ordinary release."""
import argparse
from pathlib import Path
from tempfile import TemporaryDirectory

from compare import HERE, capture_case, compare, dump, matrix, read, run, summarize
from work import audit


def check(work, label, directory):
    build = work/label
    source = read(build/'source.json')
    for name, digest in source['hashes'].items():
        if matrix.digest(build/name) != digest:
            raise ValueError(f'stale {label}/{name}')
    path = HERE/'forward.act'
    args = ['--mode', 'mir6502', '--runtime', 'standalone', '--origin', '0x3000',
            '-O2', str(path)]
    out = directory/label
    capture_case(build, out, args, matrix.digest(path))
    run([build/'artifacts', out, *args])
    result = summarize(out)
    ledger, end = audit(out)
    assert end == result['occupied_end']
    trials = [r for r in ledger if r.get('status') == 'planned']
    assert all(r['caller'].endswith('argument_staging/x_forwarding') and
               r['plan_form_passes'] == r['plan_layout_solves'] == 1 for r in trials)
    accepted = [d['data']['accepted_routines'] for d in result['decisions']
                if d['kind'] == 'selection' and d['selector'] == 'argument_staging/x_forwarding']
    assert accepted == [[1]]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('reference')
    parser.add_argument('planned')
    opt = parser.parse_args()
    if not __debug__:
        parser.error('run with assertions enabled')
    with TemporaryDirectory(dir=opt.work) as tmp:
        left, right = [check(opt.work, label, Path(tmp)) for label in (opt.reference, opt.planned)]
    result = compare(left, right, 'measurement')
    assert not result['errors'], result
    assert left['occupied_end'] == right['occupied_end']
    for key, saving in [('emission_invocations', 1), ('byte_encodings', 1), ('sizing_walks', 2)]:
        assert left['work'][key] - right['work'][key] == saving
    assert left['work'].get('selector_plan_measurements', 0) == 0
    assert right['work']['selector_plan_measurements'] == right['work']['plan_form_passes'] == 1
    result.update(hashes=right['hashes'], occupied_end=right['occupied_end'],
                  input=right['inputs']['inputs'], decisions=len(right['decisions']))
    dump(opt.work/'forward.json', result)


if __name__ == '__main__':
    main()
