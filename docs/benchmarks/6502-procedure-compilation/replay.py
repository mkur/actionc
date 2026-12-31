"""Run prelinked VM test executables on matching standalone captures."""

import argparse
import os
import subprocess
from pathlib import Path

CASES = {
    'robot-full': ('mr_robot', 'standalone_selected_full_frame'),
    'robot-standalone': ('mr_robot', 'standalone_selected_practice_frames'),
    'tn-standalone': ('tn_dispatch', 'standalone_selected_directory_panels_and_copy'),
}


def command(out, programs):
    binary, test = CASES[out.name]
    env = os.environ.copy()
    env['ACTIONC_SELECTION_IMAGE'] = str(out.resolve())
    env['ACTIONC_TN_HOME_CYCLES'] = '1'
    # The study library recompiles the source to verify the exact artifact
    # before VM execution. Apply the same study inputs to this second request.
    env['ACTIONC_PROCEDURE_DISABLE'] = (
        (out / 'disabled').read_text() if (out / 'disabled').exists() else ''
    )
    return [programs[binary], '--ignored', '--exact', test, '--nocapture'], env


def replay(folder, programs):
    passed = True
    for goal in ['O2', 'O3', 'Os']:
        for name in CASES:
            out = folder / goal / name
            if not (out / 'xex').is_file():
                continue
            args, env = command(out, programs)
            result = subprocess.run(
                args, check=False, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
            )
            (out / 'vm.log').write_bytes(result.stdout)
            ok = result.returncode == 0 and b'test result: ok. 1 passed' in result.stdout
            print(out, 'passed' if ok else 'failed')
            passed = passed and ok
    return passed


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mr_robot', type=Path)
    parser.add_argument('tn_dispatch', type=Path)
    parser.add_argument('folders', type=Path, nargs='+')
    options = parser.parse_args()
    outcomes = [replay(folder, vars(options)) for folder in options.folders]
    raise SystemExit(0 if all(outcomes) else 1)
