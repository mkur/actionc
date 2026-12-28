"""Reassemble every selected listing with MADS, preserving binary bytes."""
import argparse
from pathlib import Path
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('images', type=Path)
    options = parser.parse_args()
    listings = sorted(options.images.glob('O*/*.asm'))
    assert len(listings) == 189
    with tempfile.TemporaryDirectory() as work:
        out = Path(work) / 'selected.xex'
        for path in listings:
            out.unlink(missing_ok=True)
            subprocess.run(['mads', str(path), f'-o:{out}'], stdout=subprocess.DEVNULL, check=True)
            assert path.with_suffix('.xex').read_bytes() == out.read_bytes(), path
    print(len(listings), 'reassembled images matched')


if __name__ == '__main__':
    main()
