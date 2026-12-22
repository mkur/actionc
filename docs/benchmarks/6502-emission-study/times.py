"""Summarize six paired serial rounds. Positive differences favor the given mode."""
from collections import defaultdict
import csv
from pathlib import Path
from statistics import median
import sys
from run import MODES, PRIMARY

rows=defaultdict(dict)
with Path(sys.argv[1]).open() as stream:
    for r in csv.DictReader(stream):
        key=(r['case'],r['mode'])
        assert r['round'] not in rows[key]
        rows[key][r['round']]=[float(r[k]) for k in ('wall_s','cpu_s','rss_mib')]

for case in [*PRIMARY,'circle-dm1-cart','allocate-cart']:
    print(case,'wall median/min/max, CPU median, RSS median/peak, paired wall and CPU gains (ms) / faster pairs')
    for mode in MODES:
        times=rows[case,mode]
        assert set(times)==set('123456')
        wall,cpu,rss=zip(*times.values())
        print(mode,*(f'{x:.3f}' for x in (median(wall),min(wall),max(wall),median(cpu),median(rss),max(rss))),end='')
        for other in ['release','base','plain','joint','count']:
            if MODES.index(other)>=MODES.index(mode):
                break
            before=rows[case,other]
            dw=[before[i][0]-t[0] for i,t in times.items()]
            dc=[before[i][1]-t[1] for i,t in times.items()]
            print(f' {other} {median(dw)*1000:.1f} {median(dc)*1000:.1f} {sum(v>0 for v in dw)}/6',end='')
        print()
