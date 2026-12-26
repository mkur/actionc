"""Check the materialized change, outline accounting, copy arena and VM log."""
from collections import Counter
import csv
import re

from compare import audit, work


def check_build(row):
    name, goal = row['case'], row['goal']
    calls = []
    for side, expected in [('base', 'base'), ('final', 'read')]:
        stem = work / (side + '-' + goal) / name
        asm = stem.with_suffix('.asm').read_text()
        image = stem.with_suffix('.xex').read_bytes()
        pos = int(asm.split('global_buffer:\n')[1].split('; $')[1][:4], 16) - 0x2c00 + 6
        assert int.from_bytes(image[pos:pos+2], 'little') == int(row[expected + '_buffer'], 16)
        start, end, code = re.search(
            r'; ===== PROC FormatDirectoryRow \$([\dA-F]{4})\.\.\$([\dA-F]{4}) =====\n'
            r'(.*?); ===== END PROC FormatDirectoryRow ', asm, re.S).groups()
        assert int(end, 16) - int(start, 16) == int(row[expected + '_row'])
        for lane in (52, 53):
            label = 'spill_FormatDirectoryRow_' + str(lane)
            assert label + ':' in asm
            if side == 'final':
                assert asm.count(label) == 1
        if goal == 'Os':
            calls.append(Counter(re.findall(r'JSR\.A (\w+)', code)))
            if side == 'base':
                before = stem.with_suffix('.mir').read_text()
                bodies = re.findall(r'; ===== PROC ACTIONC.OUTLINE.Leaf.\d+ \$(\w+)\.\.\$(\w+) =====\n'
                                    r'(.*?); ===== END PROC ', asm, re.S)
                assert sorted(int(b, 16) - int(a, 16) for a, b, body in bodies
                              if 'spill_FormatDirectoryRow_52' in body) == [11, 13]
            else:
                after = stem.with_suffix('.mir').read_text()
                reload = ('  a =.b load spill sp52+0\n  store.b fixed_zp $AC, a\n'
                          '  a =.b load spill sp53+0\n  store.b fixed_zp $AD, a\n')
                assert before.count(reload) == 2 and before.replace(reload, '') == after
                for lane in (52, 53):
                    assert after.count(f'  store.b spill sp{lane}+0, a\n') >= 2
    if calls:
        old, new = calls
        assert new == Counter(proc_ACTIONC_OUTLINE_Copy=8, proc_Internal=4)
        assert not new - old and sorted((old - new).values()) == [2, 2]


def timings(text):
    blocks = re.split(r'(TN(?:DBG)?)\.ACT (ActionCart|Standalone) (Balanced|Size) (\d+) bytes', text)
    assert len(blocks) == 41 and 'test result: ok. 1 passed' in text
    values = {}
    for i in range(1, len(blocks), 5):
        program, runtime, goal, size, details = blocks[i:i+5]
        key = program.lower() + ('-cart' if runtime == 'ActionCart' else '-standalone')
        panels, = re.findall(r'InitPanels 64 files (\d+) cycles', details)
        stack, = re.findall(r'peak stack (\d+) bytes', details)
        a, b = re.findall(r'SwapWin (\d+)', details)
        small, large = re.findall(r'Copy (\d+)', details)
        assert a == b
        values[key, 'Os' if goal == 'Size' else 'O2'] = [size, panels, stack, a, small, large]
    return values


if __name__ == '__main__':
    for record in csv.DictReader((audit / 'images.csv').open()):
        if record['case'].startswith(('tn-', 'tndbg-')):
            check_build(record)
    reference = {(r['case'], r['goal']): [r[k] for k in ('bytes', 'panels', 'stack', 'swap', 'copy256', 'copy512')]
                 for r in csv.DictReader((audit / 'timings.csv').open())
                 if r['panels'] and r['side'] == 'read'}
    log = (work / 'tn.log').read_text()
    assert len(reference) == 8 and timings(log) == reference == timings(log.replace('\n', '\r\n'))
    print('TN and TNDBG pass for all linked goals and eight VM workloads.')
