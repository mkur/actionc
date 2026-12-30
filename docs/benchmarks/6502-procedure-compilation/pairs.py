"""Two independent controls per axis using one private standalone build."""

import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-selection-and-layout'))
from compare import capture_case, jobs, matrix


def pairs(work, build):
    for case, goal, args in jobs(work, False):
        family = {'robot-full': 'inline', 'tn-standalone': 'captured'}[case]
        for label, disabled in [
            ('Neither', [family, 'homes']),
            ('Homes', [family]),
            ('Source', ['homes']),
            ('Both', []),
        ]:
            os.environ['ACTIONC_PROCEDURE_DISABLE'] = ','.join(disabled)
            out = work / label / goal / case
            capture_case(work / build, out, args, matrix.digest(work / 'inputs.csv'))
            (out / 'disabled').write_text(','.join(disabled))
            if (
                not disabled
                and (out / 'xex').read_bytes() != (work / build / goal / case / 'xex').read_bytes()
            ):
                raise ValueError(f'joint assignment did not reproduce {case}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('build')
    args = parser.parse_args()
    pairs(args.work, args.build)
