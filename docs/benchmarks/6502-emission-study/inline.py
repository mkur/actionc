"""Re-use the cycle-for-growth case with a second origin for the cart."""
import csv
import json
import run


def main():
    with (run.HERE.parent/'6502-inlining-cost/cases.csv').open() as stream:
        source=next(r['source'] for r in csv.DictReader(stream) if r['case']=='prefer')
    directory=run.Path(run.sys.argv[1]).resolve()
    directory.mkdir(exist_ok=True,parents=True)
    file=directory/'prefer.act'
    file.write_text(source)
    run.corpus=lambda: {
        'prefer-'+rt:dict(source=str(file),program='prefer',runtime=rt,origin=origin)
        for rt,origin in [('standalone','0x3000'),('cart','0x30ef')]
    }
    run.main()
    for case,cycles in [('prefer-standalone',8),('prefer-cart',9)]:
        path=directory/case/'record-trace0/trace/events.jsonl'
        decisions=[json.loads(line)['data'] for line in path.open() if 'estimated_cycles_saved' in line]
        assert any(d['estimated_cycles_saved']==cycles and d['growth_bytes']==47 and
                   d['outcome']=='applied' for d in decisions),decisions


if __name__=='__main__':
    main()
