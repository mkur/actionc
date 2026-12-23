"""Count only worker samples in macOS sample(1) call graphs with Rust v0 symbols."""
from collections import Counter
import csv
from pathlib import Path
import re
import sys


def analyze(file):
    text = file.read_text().split('Total number in stack')[0]
    thread, = re.finditer(r'^    (\d+) Thread_\d+: actionc$', text, re.M)
    nodes = []
    stack = []
    for line in text[thread.end():].splitlines():
        if not line.strip():
            continue
        match = re.fullmatch(r'([ +!:|]+)(\d+) (.+)', line)
        if not match:
            raise ValueError(line)
        indent, n, symbol = match.groups()
        depth = (len(indent) - 6) // 2
        del stack[depth:]
        assert depth == len(stack)
        if stack:
            nodes[stack[-1]][0] -= int(n)
        stack.append(len(nodes))
        nodes.append([int(n), symbol, stack.copy()])
    counts = Counter()
    for n, symbol, path in nodes:
        assert n >= 0
        if not n:
            continue
        chain = ' '.join(nodes[i][1] for i in path)
        effect = '7effects11classify_op' in chain
        drop = any('7effects18MirOpEffectSummary' in nodes[i][1] and
                   'drop_glue' in nodes[i][1] for i in path)
        allocator = '(in libsystem_malloc.dylib)' in symbol
        counts['worker'] += n
        counts['allocator_leaf'] += n * allocator
        counts['classify'] += n * effect
        counts['effect_drop'] += n * drop
        counts['either'] += n * (effect or drop)
        counts['either_allocator_leaf'] += n * ((effect or drop) and allocator)
        counts['machine_value_query'] += n * ('MirMachineValueAvailability8state_at' in chain)
        counts['known_callees'] += n * ('analyze_exit_facts' in chain)
        if effect or drop:
            if 'analyze_exit_facts' in chain:
                owner = 'callee'
            elif 'verify_with_binding_phase' in chain:
                owner = 'verify'
            else:
                owner = 'other'
            counts['effects_' + owner] += n
    assert counts['worker'] == int(thread[1]) and counts['classify']
    return counts


if __name__ == '__main__':
    writer = csv.writer(sys.stdout, lineterminator='\n')
    for index, file in enumerate(map(Path, sys.argv[1:])):
        result = analyze(file)
        if not index:
            fields = list(result)
            writer.writerow(['program', *fields])
        writer.writerow([file.stem, *(result[f] for f in fields)])
