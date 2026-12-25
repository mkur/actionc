"""Summarize the linked trials. Run in the disposable source tree after run.py."""
import csv
from collections import Counter
import hashlib
from pathlib import Path
import re
from run import cases, work


def save(name, headings, rows):
    with (work / f'{name}.csv').open('w', newline='') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(headings.split())
        writer.writerows(rows)


def lines(stem, kind):
    return [r[1:] for r in csv.reader(stem.with_suffix('.log').read_text().splitlines())
            if r and r[0] == kind]


def list_pairs(text):
    # Independent listing census. Match four whole consecutive instructions.
    pattern = (r'^        LDA\.A global_(\w+) +;[^\n]*\n'
               r'        STA\.Z \$(AC|AE) +;[^\n]*\n'
               r'        LDA\.A global_\1\+1 +;[^\n]*\n'
               r'        STA\.Z \$(AD|AF) +;')
    return Counter((s, lo) for s, lo, hi in re.findall(pattern, text, re.M)
                   if int(lo, 16) + 1 == int(hi, 16))


images, sites, timings = [], [], []
for item in cases:
    case = item['case']
    before, after = [work / mode / case for mode in ('base', 'pairs')]
    stock, trial = [p.with_suffix('.xex').read_bytes() for p in (before, after)]
    combined = (work / 'all' / case).with_suffix('.xex').read_bytes()
    if not case.startswith('tn'):
        assert stock == trial == combined
        for mode in ('pairs', 'all'):
            assert before.with_suffix('.asm').read_bytes() == (work / mode / case).with_suffix('.asm').read_bytes()
    observed = list_pairs(before.with_suffix('.asm').read_text())
    typed = Counter()
    qualified = Counter()
    for r in lines(before, 'site'):
        if r[0] != 'pair':
            continue
        key = (r[1].replace('.', '_'), r[2])
        # Module symbols have a generated ID in MIR and a display name in the listing.
        # This is solely a reporting join after selection.
        mangled = re.fullmatch(r'M_(.+)_[0-9A-F]{8}', key[0])
        if mangled:
            names = [k for k in observed if k[0].upper() == mangled[1] and k[1] == key[1]]
            if names:
                assert len(names) == 1
                key, = names
                r[1] = key[0]
        typed[key] += 1
        if r[-1] == 'eligible':
            qualified[key] += 1
        if observed[key] > 1:
            sites.append([case, *r[1:10], r[10] if len(r) == 11 else 'rejected'])
    for key, n in observed.items():
        if n >= 2:
            assert typed[key] == n, (case, key, n, typed)
    n_raw = sum(n for n in observed.values() if n >= 2)
    pairs = [g for g in lines(after, 'group') if g[0] == 'pair' and g[-1] == 'true']
    images.append([case, len(stock), len(trial), len(stock)-len(trial), n_raw,
                   sum(n for k, n in qualified.items() if observed[k] > 1),
                   len(pairs), len(combined), hashlib.sha256(trial).hexdigest(), hashlib.sha256(combined).hexdigest()])
    if not case.startswith('tn'):
        continue
    for mode in ['base', 'scale', 'second', 'small', 'pairs', 'all']:
        stem = work / mode / case
        image = stem.with_suffix('.xex').read_bytes()
        listing = stem.with_suffix('.asm').read_text()
        assert lines(stem, 'decision') == [['Ok(())']], (case, mode)
        groups = [g for g in lines(stem, 'group') if g[-1] == 'true']
        assert listing.count('JSR.A proc_ACTIONC_OUTLINE_') == sum(int(g[3]) for g in groups)
        calls = '+'.join(f'{g[1]}={g[3]}' for g in groups)
        a = int(listing.split('global_buffer:\n')[1].split('; $')[1][:4], 16) - int(item['origin'], 16) + 6
        buf = int.from_bytes(image[a:a+2], 'little')
        log = stem.with_suffix('.vm').read_text()
        init, = re.findall(r'TN InitPanels 64 files (\d+) cycles', log)
        swap, repeat = re.findall(r'SwapWin (\d+)', log)
        assert swap == repeat
        small, large = re.findall(r'Copy (\d+)', log)
        peak, = re.findall(r'Peak (\d+)', log)
        hits = dict(re.findall(r'Calls ACTIONC.OUTLINE\.(\w+) (\d+)', log))
        assert len(hits) == len(groups)
        extras = sum(int(v) for k, v in hits.items() if k.startswith('Scale2Extra'))
        timings.append([case, mode, calls, len(image), len(stock)-len(image), f'{buf:04X}',
                        init, swap, small, large, peak, hits['Scale2'], hits.get('Pair1', 0),
                        hits.get('Pair2', 0), extras, hashlib.sha256(image).hexdigest()])

save('images', 'case previous_bytes pair_bytes pair_saved repeated_pair_sites eligible pair_helpers all_bytes pair_sha256 all_sha256', images)
save('sites', 'case global scratch routine block first_op pre_outline_pc physical witness call result', sites)
save('timings', 'case mode calls bytes saved buffer init_panels_64 swap copy_256 copy_512 peak_stack v_calls s_calls currentDir_calls extra_index_calls sha256', timings)
