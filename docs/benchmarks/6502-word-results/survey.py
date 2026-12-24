"""Cross-check the typed probes against the *selected* listings and assemble experiments."""
from collections import Counter
import csv
from pathlib import Path
import re
import subprocess
import sys

work = Path(sys.argv[1])
base = work / 'base'
ops = {'ADC': 'add', 'SBC': 'sub', 'AND': 'and', 'ORA': 'or', 'EOR': 'xor'}
variants = {'control': set(), 'arithmetic': {'add', 'sub'}, 'all': set(ops.values()) | {'shift'}}


def candidates(lines):
    body = []
    for n, line in enumerate(lines):
        if line.startswith('; ===== PROC '):
            proc = line.split()[3]
            body = []
        m = re.fullmatch(r'        ([A-Z]+)(?:\.([AZ]))? *([^;]*?) *; \$(\w+): ([0-9A-F ]+).*', line)
        if not m:
            body = []
            continue
        op, mode, value, pc, data = m.groups()
        operand = int.from_bytes(bytes.fromhex(data)[1:], 'little') if mode else None
        body.append((op, operand, value, int(pc, 16)))
        w = body[-8:]
        if len(w) != 8 or w[2][0] not in ops:
            continue
        if [o[0] for o in w] != ['STA', 'LDA', w[2][0], 'STA', 'LDA', 'STA', 'LDA', 'STA']:
            continue
        if w[0][1] != w[4][1] or w[3][1] != w[6][1] or w[0][1] == w[3][1]:
            continue
        if not all(w[k][2].startswith(('spill_', '$')) for k in (0, 3)):
            continue
        # A low ASL followed by a high ADC doubles the word.
        assert len(body) >= 9
        kind = 'shift' if body[-9][0] == 'ASL' else ops[w[2][0]]
        assert body[-9][0] == ('ASL' if kind == 'shift' else w[2][0])
        lo, hi, dest, upper = [w[k][1] for k in (0, 3, 5, 7)]
        assert None not in (lo, hi, dest, upper) and upper == dest + 1
        assert len({lo, hi, dest, upper}) == 4
        assert all(w[k][2].startswith('#') or w[k][1] is not None for k in (1, 2))
        high_reads = {w[1][1], w[2][1]} - {None}
        assert not high_reads.intersection({lo, dest}), (proc, w)
        assert not any(0xd000 <= addr <= 0xd7ff for addr in high_reads)
        size = w[5][3] - w[4][3] + w[7][3] - w[6][3]
        yield proc, kind, n-7, w, 2*size, 2*size+4


def probe(stem):
    stages, readers = set(), {}
    final = []
    for line in stem.with_suffix('.log').read_text().splitlines():
        if line.startswith('reader\t'):
            _, rid, block, index, lane, reader = line.split('\t')
            m = re.fullmatch(r'Op \{ block: MirBlockId\((\d+)\), op_index: (\d+) \}', reader)
            assert m, line
            readers[rid, block, index, lane] = f'b{m[1]}:{m[2]}'
            continue
        if not line.startswith('audit\t'):
            continue
        _, phase, rid, name, block, index, op, dest, pair, ordinary, old, dead = line.split('\t')
        key = (rid, block, op, dest)
        if phase == 'staged':
            if dead == 'true':
                stages.add(key)
            continue
        assert phase == 'materialized'
        uses = [readers.get((rid, block, index, k), '') for k in ('0', '3')]
        assert any(uses) == (dead == 'false')
        final.append((key, name, index, pair, ordinary, old, uses))
    return final, stages


def check_inputs(mir, key, index, kind):
    rid, block, _, _ = key
    routine = mir.split(f'\nroutine r{rid} ', 1)[1].split('\nroutine ', 1)[0]
    body = routine.split(f'\nb{block} ', 1)[1].splitlines()[1:]
    i = int(index)
    window = [s.strip() for s in body[i:i+8]]
    assert body[i-1].startswith('  a =.b a ' + ('lsh' if kind == 'shift' else kind) + ' ')
    assert window[1].startswith(('a =.b load ', 'a =.b #'))
    assert window[2].startswith('a =.b a ' + ('add' if kind == 'shift' else kind) + ' ')
    for op in (window[1], window[2]):
        assert not any(word in op for word in ('volatile', 'fixed_zp', 'indirect', '['))
        for g in re.findall(r'global (g\d+)', op):
            assert ' absolute ' not in re.search(r'^global '+g+r' .*', mir, re.M)[0]


def assemble(case, variant, source, edits):
    folder = work / variant
    folder.mkdir(exist_ok=True)
    asm = folder / (case + '.asm')
    xex, lab = asm.with_suffix('.xex'), asm.with_suffix('.lab')
    lines = source.copy()
    # Keep both producer operations, their inputs and low-before-high store order.
    # Pin deferred RAM addresses to the control, moving only code labels in the XEX.
    shifts = []
    for n, w, size in edits:
        lines[n], lines[n+3] = lines[n+5], lines[n+7]
        lines[n+4:n+8] = [''] * 4
        shifts.append((w[7][3], size))
    text = '\n'.join(lines) + '\n'
    origin = int(re.search(r'ACTIONC_ORIGIN = \$(\w+)', text)[1], 16)

    def equate(m):
        delta = int(m[2], 16)
        return m[1] + f'{delta-sum(s for pc,s in shifts if pc < origin+delta):04X}'

    text = re.sub(r'^(loc_\w+ = ACTIONC_ORIGIN \+ \$)(\w+)', equate, text, flags=re.M)
    header = r'^; ===== PROC (\S+) \$\w+\.\.\$\w+'
    for label, regexp in [('begin', header), ('end', r'^; ===== END PROC ')]:
        seq = iter(range(10000))
        text = re.sub(regexp, lambda m: f'audit_{label}_{next(seq)}:\n{m[0]}', text, flags=re.M)
    asm.write_text(text)
    subprocess.run(['mads', str(asm), '-s', '-o:'+str(xex), '-t:'+str(lab)], check=True)
    original = (base / xex.name).read_bytes()
    if not edits:
        assert original == xex.read_bytes(), case
    assert len(original) - xex.stat().st_size == sum(item[2] for item in edits)
    labels = {p[2]: p[1] for p in map(str.split, lab.read_text().splitlines()) if len(p) == 3}
    seq = iter(range(10000))

    def relocate(m):
        i = next(seq)
        return f"; ===== PROC {m[1]} ${labels[f'AUDIT_BEGIN_{i}']}..${labels[f'AUDIT_END_{i}']}"

    asm.write_text(re.sub(header, relocate, text, flags=re.M))
    return xex.stat().st_size


def write_csv(name, fields, rows):
    with (work / name).open('w', newline='') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(fields.split())
        writer.writerows(rows)


sites, sizes = [], []
for file in sorted(base.glob('*.asm')):
    case = file.stem
    lines = file.read_text().splitlines()
    mir = file.with_suffix('.mir').read_text()
    final, stages = probe(file)
    edits = {v: [] for v in variants}
    count = Counter()
    pairs = list(candidates(lines))
    assert len(pairs) == len(final), (case, len(pairs), len(final))
    for (proc, kind, n, w, size, cycles), (key, name, index, pair, ordinary, old, uses) in zip(pairs, final):
        rid, block, op, dest = key
        assert proc.upper().replace('.', '_') in name.upper(), (proc, name)
        assert ops[w[2][0]] == op.lower(), (case, proc, op)
        assert pair == 'true'
        status = 'fixed' if ordinary != 'true' else 'live' if any(uses) else 'trial'
        count[status] += 1
        if status == 'trial':
            assert key in stages, (case, key)
            check_inputs(mir, key, index, kind)
            for variant, allowed in variants.items():
                if kind in allowed:
                    edits[variant].append((n, w, size))
        sites.append([case, proc, f'r{rid}:b{block}:{index}', f'{w[0][3]:04X}', kind,
                      w[5][2], w[1][2], w[2][2], old, *uses, status, size, cycles])
    sizes.append([case, len(pairs), count['live'], count['fixed'], count['trial'],
                  *(assemble(case, v, lines, edits[v]) for v in variants)])
assert len(sizes) == 30
write_csv('sites.csv', 'case routine mir first_store operation target high_source high_rhs old_shape low_reader high_reader status bytes cycles', sites)
write_csv('sizes.csv', 'case sites live fixed trial control arithmetic all', sizes)
