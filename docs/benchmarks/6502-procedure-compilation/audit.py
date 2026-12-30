"""Reject incomplete or inconsistent one-build claims before looking at speed."""

import sys
from pathlib import Path

from controls import check_work, jobs, matrix, read, runtime, summarize

# isort: split
from compare import events, manifest
from evidence import save

LABELS = {'Control': 'Established', 'Strict': 'Strict', 'Forecast': 'Estimated'}
ORACLES = {'Strict': 'Checked', 'Forecast': 'VerifyEstimate'}
KEYS = [
    'materializations',
    'form_selection_passes',
    'plan_form_passes',
    'plan_layout_solves',
    'byte_encodings',
]


def check_claim(work, ledger, visits):
    check_work(work, True)
    if any(work.get(key) != 1 for key in KEYS) or work.get('budget_admissions'):
        raise ValueError('not one build')
    if sum(e['kind'] == 'core' for e in ledger) != 1 or any(
        sum(e.get(key, 0) for e in ledger) != 1 for key in KEYS[1:]
    ):
        raise ValueError('ledger disagrees with work')
    n = work['procedure_planned_routines']
    if (
        work['procedure_unique_expansions'] >= n
        or work['procedure_unique_blocks'] >= work['code_regions_visited']
    ):
        raise ValueError('complete pass split across requests')
    if not (
        len(set(visits)) == work['procedure_unique_expansions']
        and len(visits)
        == work['regional_expansions']
        == work['procedure_unique_expansions'] + work.get('procedure_repeat_expansions', 0)
        and len(visits) + work['procedure_lowering_hits']
        == n * (work.get('procedure_tail_replays', 0) + work.get('procedure_binding_replays', 0))
        and work['procedure_unique_blocks'] + work.get('procedure_repeat_blocks', 0)
        == work['regional_blocks']
        and work['regional_ops'] == work['procedure_selected_ops']
    ):
        raise ValueError('inconsistent visit accounting')


def match(actual, expected):
    for key in ('inputs', 'decisions', 'occupied_end'):
        if actual[key] != expected[key]:
            raise ValueError(f'{key} differs')
    for key in ('xex', 'output', 'diagnostics', 'listing'):
        if actual['hashes'][key] != expected['hashes'][key]:
            raise ValueError(f'{key} differs')


def vm(out, case):
    state, cycles, obs, abi = runtime(out, case)
    if state == 'missing':
        raise ValueError(f'no VM record in {out}')
    if state == 'fail' and 'test result: FAILED' not in (out / 'vm.log').read_text():
        raise ValueError(f'incomplete VM run in {out}')
    return state, cycles, obs, abi


def audit(work, previous):
    rows = []
    for case, goal, args in jobs(work, True):
        for label, policy in LABELS.items():
            dest = work / label / goal / case
            actual = summarize(dest)
            if actual['inputs'] != {'args': args, 'inputs': matrix.digest(work / 'inputs.csv')}:
                raise ValueError(f'unmatched input at {dest}')
            if manifest(dest)['selection_policy'] != policy:
                raise ValueError(f'wrong policy at {dest}')
            state = vm(dest, case)
            counts = actual['work']
            check_work(counts, label != 'Control')
            if label == 'Control':
                original = previous / 'B' / goal / case
                match(actual, summarize(original))
                if state != vm(original, case):
                    raise ValueError(f'B VM mismatch at {dest}')
                continue
            visits = [
                e['data']['routine'] for e, _ in events(dest) if e['kind'] == 'procedure-expand'
            ]
            check_claim(counts, read(dest / 'ledger.json'), visits)
            if goal != 'O2' or case == 'robot-standalone':
                continue
            other = work / ORACLES[label] / goal / case
            if manifest(other)['selection_policy'] != policy:
                raise ValueError('different replay policy')
            checked = summarize(other)
            match(actual, checked)
            if vm(other, case) != state or state[0] != 'pass':
                raise ValueError(f'VM replay failed at {other}')
            shadow = checked['work']
            for counter, oracle in [
                ('regional_relinks', 'links'),
                ('procedure_tail_replays', 'expansions'),
                ('procedure_binding_replays', 'bindings'),
            ]:
                if counts[counter] != shadow.get('fixed_procedure_' + oracle + '_checked'):
                    raise ValueError(f'missing independent {oracle} at {dest}')
            rows.append(
                dict(
                    policy=policy,
                    case=case,
                    **{k: counts[k] for k in KEYS},
                    **{
                        k: counts[k]
                        for k in (
                            'procedure_planned_routines',
                            'procedure_unique_expansions',
                            'regional_expansions',
                            'procedure_lowering_hits',
                            'procedure_unique_blocks',
                            'regional_blocks',
                            'procedure_tail_replays',
                            'procedure_binding_replays',
                            'regional_relinks',
                        )
                    },
                    output_sha256=actual['hashes']['output'],
                )
            )
    save(work / 'fixed.csv', rows)


if __name__ == '__main__':
    audit(*map(Path, sys.argv[1:]))
