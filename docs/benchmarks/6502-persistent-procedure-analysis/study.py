"""One standalone release executable per policy. Vary only request-local reuse."""
from pathlib import Path
import os
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '6502-incremental-rewrite-validation'))
import measure_validation as measure

MODES = {'Off': 'off', 'Facts': 'facts', 'Homes': 'homes', 'Lower': 'lower',
         'Blocks': 'blocks', 'All': 'all', 'Shadow': 'shadow'}


def configure(label):
    os.environ['ACTIONC_PERSISTENCE_RUN'] = MODES[label[1:]]


def main(root, action, labels):
    if action in ('controls', 'matrix'):
        measure.timed(root, labels, action == 'matrix', configure=configure)
        return
    for label in labels:
        if action in ('capture', 'full'):
            measure.capture(root, label, action == 'full', configure=configure, base='Off')
        elif action == 'alloc':
            measure.allocations(root, label, configure=configure)
        else:
            raise ValueError(action)


if __name__ == '__main__':
    main(Path(sys.argv[1]), sys.argv[2], sys.argv[3:])
