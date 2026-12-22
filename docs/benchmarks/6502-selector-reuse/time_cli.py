"""Six balanced rounds of fresh release compiles with comparisons after each process."""
import csv
import itertools
from pathlib import Path
import sys
from types import SimpleNamespace
import contextlib

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-emission-study'))
from run import PRIMARY, run

CASES = (*PRIMARY, 'circle-dm1-cart', 'allocate-cart')
VERSIONS = ('base', 'one', 'two')


def measure(directory, case, variant, number):
    root = directory/variant
    args = SimpleNamespace(out=root/'cases', release=root)
    with contextlib.redirect_stdout(sys.stderr):
        result = run(args, case, 'release', 'time', number)
    result[1] = variant
    return result


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    directory = Path(sys.argv[1]).resolve()
    for case in CASES:
        for version in VERSIONS:
            measure(directory, case, version, 0)
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'version', 'round', 'wall_s', 'cpu_s', 'rss_mib'])
    orders = list(itertools.permutations(VERSIONS))
    for number, index in enumerate([0, 5, 3, 2, 4, 1], 1):
        for case in CASES:
            for version in orders[index]:
                writer.writerow(measure(directory, case, version, number))
                sys.stdout.flush()
