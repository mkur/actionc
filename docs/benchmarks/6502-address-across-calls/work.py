"""Measure compiler work and compare the placed MIR with the unmodified build."""
import csv
import json
import os
import subprocess
from collect import matrix, options, work
from concurrent.futures import ThreadPoolExecutor

metrics = ['materializations','emission_invocations','inner_emission_probes','outline_trials',
           'late_cleanup_preservation_replays','pipeline_attempts']


def measure(row):
    name=row['case']
    out=[]
    for side in ('base','read'):
        dest=work/(side+'-Os')
        trace=dest/(name+'-trace')
        env={k:v for k,v in os.environ.items() if not k.startswith('AUDIT_')}
        if side=='read':
            env['AUDIT_READ']='1'
        args=[work/side/'actionc-emit','--profile','modern','--backend','mir6502',*options(row,'Os')]
        if side=='read':
            with (dest/(name+'.mir')).open('wb') as stream:
                subprocess.run([*args,'--emit-materialized-mir6502',row['source']],env=env,stdout=stream,check=True)
        subprocess.run([*args,'--emit-map','--trace-mir6502',trace,'--trace-max-bytes','65536',row['source']],
                       env=env,stdout=subprocess.DEVNULL,check=True)
        info=json.loads((trace/'manifest.json').read_text())
        assert info['output_sizes']['load_file_bytes']==(dest/(name+'.xex')).stat().st_size
        counts=info['work']
        out.append([name,side,*[counts.get(k,0) for k in metrics]])
    return out


if __name__=='__main__':
    with ThreadPoolExecutor(2) as pool, (work/'work.csv').open('w',newline='') as stream:
        writer=csv.writer(stream,lineterminator='\n')
        writer.writerow(['case','side',*metrics])
        for pair in pool.map(measure,[r for r in matrix if r['case'].startswith('tn')]):
            writer.writerows(pair)
