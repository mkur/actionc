"""Paired follow-up for TN peak RSS and CIRCLE.DM1 elapsed time."""
import csv
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent/'6502-selector-reuse'))
from time_cli import measure


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('comparisons require Python assertions')
    directory = Path(sys.argv[1]).resolve()
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'version', 'round', 'wall_s', 'cpu_s', 'rss_mib'])
    for case, pairs in [('tn-cart', 8), ('circle-dm1-cart', 24)]:
        for version in ('base', 'two'):
            measure(directory, case, version, 7)
        for number in range(8, 8 + pairs):
            for version in (('base', 'two') if number % 2 == 0 else ('two', 'base')):
                writer.writerow(measure(directory, case, version, number))
                sys.stdout.flush()
