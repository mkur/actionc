"""One-off listing experiments for b6a2cf4b. Only run on the specified corpus."""
from pathlib import Path
import re
import subprocess
import sys


def instructions(*ops):
    return ''.join('        ' + op + '\n' for op in ops)


def assemble(case, name, text):
    root = out / name
    root.mkdir(exist_ok=True)
    asm = root / (case + '.asm')
    xex, lab = asm.with_suffix('.xex'), asm.with_suffix('.lab')
    original = base / xex.name
    # Don't rely on stale addresses after changing instruction lengths.
    header = r'^; ===== PROC (\S+) \$\w+\.\.\$\w+'
    starts = list(re.finditer(header, text, re.M))
    seq = iter(range(len(starts)))
    text = re.sub(header, lambda m: f'audit_start_{next(seq)}:\n{m[0]}', text, flags=re.M)
    seq = iter(range(len(starts)))
    text = re.sub('^; ===== END PROC ', lambda m: f'audit_end_{next(seq)}:\n{m[0]}', text, flags=re.M)

    def run():
        asm.write_text(text)
        subprocess.run(['mads', str(asm), '-s', '-o:' + str(xex), '-t:' + str(lab)], check=True)
        return xex.stat().st_size - original.stat().st_size

    delta = run()
    if name == 'control':
        assert original.read_bytes() == xex.read_bytes(), case
    if delta and ' = ACTIONC_ORIGIN + ' in text:
        text = re.sub(r' = ACTIONC_ORIGIN \+ \$(\w+)',
                      lambda m: f' = ACTIONC_ORIGIN + ${int(m[1], 16) + delta:04X}', text)
        assert run() == delta
    labels = {p[2]: p[1] for p in map(str.split, lab.read_text().splitlines()) if len(p) == 3}
    seq = iter(range(len(starts)))

    def relocate(m):
        i = next(seq)
        return f"; ===== PROC {m[1]} ${labels[f'AUDIT_START_{i}']}..${labels[f'AUDIT_END_{i}']}"

    asm.write_text(re.sub(header, relocate, text, flags=re.M))
    print(case, name, delta, flush=True)


def kernels(case, text):
    change, n = re.subn(
        r'^        STA.A spill_BENCH_GUESSING_Run_16 .*\n(?:.*\n){5}'
        r'        STA.A global_BENCH_GUESSING_guessStep\+1 .*\n',
        instructions('STA.A global_BENCH_GUESSING_guessStep', 'LDA #$00',
                     'STA.A global_BENCH_GUESSING_guessStep+1'), text, flags=re.M)
    assert n == 1
    assemble(case, 'store', change)
    change, n = re.subn(r'^        TXA .*\n(?:.*\n){3}        LDA.A global_BENCH_BSORT_sortTable,Y .*\n',
                        '', text, flags=re.M)
    assert n == 1
    assemble(case, 'reuse', change)
    change, n = re.subn(r'^        LDA #\$FF .*\n        CMP.Z .*\n(        LDA #\$1F .*\n)        SBC.Z ',
                        r'\1        CMP.Z ', text, flags=re.M)
    assert n == 4
    assemble(case, 'bound', change)


def blit(case, text):
    copy = case.startswith('boing')
    proc = 'BOING_Blit' if copy else 'LANDER_BlitXor'
    col = f'local_{proc}_col'
    loop = f'loc_{proc}_2'
    a, b = text.split(f'loc_{proc}_1:\n', 1)
    body, c = b.split(f'        BCC {loop} ', 1)
    tail = c.split('\n', 1)[1]
    a += f'loc_{proc}_1:\n'
    if copy:
        # Keep both complete additions and Y=0. Only X carries the column.
        full = '        CLC ' + body.split('        CLC ', 1)[1].split('        INC.A ', 1)[0]
        full = full.replace('LDA.A ' + col, 'TXA')
        x = instructions('LDX #$00') + loop + ':\n' + instructions('TXA') + full
        x += instructions('INX', 'CPX #$0C', 'BCC ' + loop, 'STX.A ' + col)
        assemble(case, 'counter', a + x + tail)
        indexed = instructions('LDA (param_BOING_Blit_source),Y', 'STA (param_BOING_Blit_dest),Y')
        # Conditional ceilings. Both change scratch writes and bus accesses.
        pre = body.split(loop + ':')[0] + loop + ':\n'
        end = '        INC.A ' + body.split('        INC.A ')[1]
        assemble(case, 'indexed', a + pre + instructions('TAY') + indexed + end +
                 instructions('BCC ' + loop) + tail)
    else:
        indexed = instructions('STY.Z $E2', 'LDA (param_LANDER_BlitXor_source),Y',
                               'EOR (param_LANDER_BlitXor_dest),Y', 'STA (param_LANDER_BlitXor_dest),Y')
    y = instructions('LDY #$00') + loop + ':\n' + indexed
    y += instructions('INY', 'CPY #$0C' if copy else 'CPY #$04', 'BCC ' + loop,
                      ('STY.A ' if copy else 'STY.Z ') + col)
    assemble(case, 'indexed-counter' if copy else 'counter', a + y + tail)


def pointer(case, text):
    a, b = text.split('proc_Range:\n')
    body, c = b.split('; ===== END PROC Range')
    body, n = re.subn(r'        LDA.Z param_Range_[sc] .*\n        STA.Z \$AC .*\n'
                      r'        LDA.Z \$E[BE] .*\n        STA.Z \$AD .*\n', '', body)
    assert n == 4
    a1, a2 = body.split('loc_Range_2:\n')
    a2, a3 = a2.split('loc_Range_3:\n')
    a3, a4 = a3.split('loc_Range_4:\n')

    def indirect(chunk):
        pre, post = chunk.split('        LDA (param_Range_c),Y ', 1)
        return (pre.replace('($AC)', '(param_Range_s)') + '        LDA (param_Range_c),Y '
                + post.replace('($AC)', '(param_Range_c)'))

    body = (a1.replace('($AC)', '(param_Range_s)') + 'loc_Range_2:\n' + indirect(a2) +
            'loc_Range_3:\n' + a3 + 'loc_Range_4:\n' + indirect(a4))
    assert '($AC)' not in body
    assemble(case, 'direct', a + 'proc_Range:\n' + body + '; ===== END PROC Range' + c)


def practice(case, text):
    # On these edges 0 <= y < 20. 5*y fits in 7 bits, so only the last
    # two shifts can carry. Leave the following address additions intact.
    def replace(src, proc, fuse=False):
        take = proc == 'TakeItem'
        y = ('local_' if take else 'param_') + 'PLAY_' + proc + '_y'
        a, b = src.split('proc_PLAY_' + proc + ':\n')
        body, c = b.split('; ===== END PROC PLAY.' + proc)
        if take:
            pre, sites = body.split('loc_PLAY_TakeItem_7:\n')
            pre += 'loc_PLAY_TakeItem_7:\n'
            high = '$E1' if 'JSR.A proc_actionc_MultB ' in sites else '$E7'
            add = '        ADC.Z local_PLAY_TakeItem_x '
        else:
            pre, sites = body.split('        LDA #$28 ')
            add, high = '        ADC.A global_PLAY_col ', '$E2'
        before, tail = sites.split(add)
        assert before.endswith('18\n') and '        LDA.Z ' + y + ' ' in before
        ops = ['LDA.Z ' + y, 'ASL', 'ASL', 'CLC', 'ADC.Z ' + y,
               'LDX #$00', 'STX.Z ' + high, 'ASL', 'ASL', 'ROL.Z ' + high,
               'ASL', 'ROL.Z ' + high]
        if fuse:
            change = instructions(*ops, 'CLC')
        else:
            if take:
                last = 'STX.Z $E1' if high == '$E1' else 'STA.Z $E7'
            else:
                last = 'STX.Z $E2'
            following = before.rsplit('        ' + last + ' ', 1)[1].split('\n', 1)[1]
            change = instructions(*ops, 'STA.Z $E0') + following
        return (a + 'proc_PLAY_' + proc + ':\n' + pre + change + add + tail +
                '; ===== END PROC PLAY.' + proc + c)

    take = replace(text, 'TakeItem')
    assemble(case, 'take', take)
    assemble(case, 'support', replace(text, 'Support'))
    assemble(case, 'both', replace(take, 'Support'))
    assemble(case, 'fused', replace(replace(text, 'TakeItem', True), 'Support', True))


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Run without -O')
    out = Path(sys.argv[1])
    base = out / 'mir6502'
    programs = [('bench', kernels), ('boing', blit), ('lander', blit),
                ('tn', pointer), ('robot', practice)]
    for program, probe in programs:
        if '--practice-only' in sys.argv and program != 'robot':
            continue
        for runtime in ['standalone', 'cart']:
            if runtime == 'cart' and program in ('bench', 'robot'):
                continue
            case = program + '-' + runtime
            listing = (base / (case + '.asm')).read_text()
            assemble(case, 'control', listing)
            probe(case, listing)
