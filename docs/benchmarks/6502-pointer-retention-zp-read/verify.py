"""Reassemble changed listings, compare transferred facts, maps and trace output."""
import csv
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import subprocess
import tempfile

from compare import audit, work, options, matrix, cases, compile_image


def abi(text, xex):
    assert xex[-6:-2] == bytes.fromhex('e202e302')
    run = int.from_bytes(xex[-2:], 'little')
    routines = re.findall(r'^\$([0-9A-F]{4}) (.+)$', text, re.M)
    entry, = [name for addr, name in routines if int(addr, 16) == run]
    signatures = re.findall(r'^signature \$([0-9A-F]{4}) (.+?) (kind=.+)$', text, re.M)
    assert signatures and all((addr, name) in routines for addr, name, _ in signatures)
    return entry, [(name, fields) for _, name, fields in signatures]


def assemble(stem, origin, target, expected, tmp):
    marker = f'ACTIONC_ORIGIN = ${origin:04X}\n'
    text = stem.with_suffix('.asm').read_bytes().decode().replace('\r\n', '\n')
    assert text.count(marker) == 1
    asm, built = tmp / 'test.asm', tmp / 'test.xex'
    for eol in ('\n', '\r\n'):
        moved = text.replace(marker, f'ACTIONC_ORIGIN = ${target:04X}\n')
        asm.write_bytes(moved.replace('\n', eol).encode())
        built.unlink(missing_ok=True)
        subprocess.run(['mads', asm, '-s', '-o:' + str(built)], check=True)
        assert built.read_bytes() == expected, (stem, target, eol)


def check(record):
    name, goal = record['case'], record['goal']
    row = sources[name]
    origin = int(row['origin'], 16)
    stem = work / ('final-' + goal) / name
    image = stem.with_suffix('.xex').read_bytes()
    base = work / ('base-' + goal) / name
    moved = dict(row, origin=hex(origin + 512))
    other = compile_image(moved, goal, 'moved-' + goal)
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        assemble(stem, origin, origin, image, tmp)
        assemble(stem, origin, origin + 512, other, tmp)
        assemble(work / ('moved-' + goal) / name, origin + 512, origin + 512, other, tmp)

        def emit(side, src, mode, trace=None):
            extra = [] if trace is None else ['--trace-mir6502', tmp / trace, '--trace-max-bytes', '65536']
            return subprocess.check_output([work / side / 'actionc-emit', '--profile', 'modern',
                                            '--backend', 'mir6502', *options(src, goal),
                                            '--emit-' + mode, *extra, src['source']])

        assert emit('new', row, 'load', 'load') == image
        plain = emit('new', row, 'map')
        assert plain == emit('new', row, 'map', 'map')
        contract = abi(plain.decode(), image)
        assert abi(emit('base', row, 'map').decode(), base.with_suffix('.xex').read_bytes()) == contract
        assert abi(emit('new', moved, 'map').decode(), other) == contract
        for trace in ['map', 'load']:
            manifest = json.loads((tmp / trace / 'manifest.json').read_text())
            assert manifest['output_sizes']['load_file_bytes'] == len(image)
            if goal == 'Os' and name in counts:
                for key, value in counts[name].items():
                    assert manifest['work'].get(key, 0) == value, (name, key)
    print(name, goal, 'ok', flush=True)


if __name__ == '__main__':
    sources = {r['case']: r for r in matrix + list(cases())}
    counts = {r['case']: {k: int(v) for k, v in r.items() if k not in ('case', 'side')}
              for r in csv.DictReader((audit / 'work.csv').open()) if r['side'] == 'read'}
    rows = [r for r in csv.DictReader((audit / 'images.csv').open()) if int(r['saved'])]
    assert len(rows) == 14 and len(counts) == 4
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(check, rows))
