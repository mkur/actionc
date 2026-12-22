"""Fresh release CLI processes. Run from the source tree, with absolute output paths."""
import argparse
import concurrent.futures
import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import time

HERE = Path(__file__).resolve().parent
MODES = ('release', 'base', 'plain', 'joint', 'count', 'record')
PRIMARY = ('robot-standalone', 'tn-cart')


def corpus():
    with (HERE.parent/'6502-byte-products/images.csv').open() as f:
        cases = {r['program']+'-'+r['runtime']: r for r in csv.DictReader(f) if r['tree']=='workspace'}
    cases['robot-cart'] = dict(cases['robot-standalone'], runtime='cart')
    return cases


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(args, case, mode, action, idx=0):
    out = args.out / case / (mode + '-' + action + str(idx))
    out.mkdir(parents=True, exist_ok=True)
    spec = corpus()[case]
    env = os.environ.copy()
    for key in ('MIR_LOG','MIR_CHECK','MIR_STUDY','MIR_OUTPUT','MIR_PRED','ACTIONC_MIR6502_PEEPHOLES'):
        env.pop(key, None)
    timed = action == 'time'
    trace = action in ('trace','truncated')
    alt = mode != 'release'
    directory = args.probe if alt else args.release
    cmd = [directory / ('actionc-emit' if trace else 'actionc')]
    if trace:
        cmd.extend(['--profile','modern','--backend','mir6502','--trace-routine','r0',
                    '--trace-mir6502',out/'trace','--emit-listing'])
        if action == 'truncated':
            cmd.extend(['--trace-max-bytes','0'])
    else:
        cmd.extend(['--mode','mir6502','-o',out/'image.xex'])
        if not timed:
            cmd.extend(['--listing',out/'listing.asm'])
    cmd.extend(['--runtime',spec['runtime'],'--origin',spec['origin']])
    if spec['program']=='robot':
        cmd.extend(['--module-path','samples/mr-robot/practice'])
    cmd.append(spec['source'])
    if alt:
        env['MIR_STUDY']=mode
        if not timed:
            env.update(MIR_LOG=str(out/'events.json'), MIR_OUTPUT=str(out/'output'))
        if action=='check':
            env['MIR_CHECK']='1'
        if action=='predict':
            env['MIR_PRED']='1'
    with (out/'out').open('wb') as stdout, (out/'err').open('wb') as stderr:
        start=time.monotonic()
        proc=sp.Popen(cmd,stdout=stdout,stderr=stderr,env=env)
        _,status,usage=os.wait4(proc.pid,0)
        wall=time.monotonic()-start
        proc.returncode=os.waitstatus_to_exitcode(status)
    if proc.returncode:
        raise RuntimeError(str(out)+'\n'+(out/'err').read_text()[-1500:])
    if alt:
        baseline=args.out/case/'release-ref0'
        reference=args.out/case/'base-ref0'
        if not trace:
            for file in (['image.xex'] if timed else ['image.xex','listing.asm']):
                assert (out/file).read_bytes()==(baseline/file).read_bytes(),(case,mode,file)
        if not timed and out!=reference:
            assert (out/'output').read_bytes()==(reference/'output').read_bytes(),(case,mode,'output')
    elif timed:
        assert (out/'image.xex').read_bytes()==(args.out/case/'release-ref0/image.xex').read_bytes()
    rss=usage.ru_maxrss/(1024**2 if sys.platform=='darwin' else 1024)
    print(case,mode,action,idx,round(wall,3),flush=True)
    return [case,mode,idx,f"{wall:.6f}",f"{usage.ru_utime+usage.ru_stime:.6f}",f"{rss:.3f}"]


def qualify(args,case):
    for task in args.steps.split(','):
        mode, action = task.split(':')
        run(args,case,mode,action)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('out','release','probe'):
        parser.add_argument(name,type=Path)
    parser.add_argument('steps',help='time or comma-separated mode:action list')
    parser.add_argument('--cases',default=','.join(PRIMARY))
    parser.add_argument('--jobs',type=int,default=3)
    args=parser.parse_args()
    args.out=args.out.resolve()
    cases=list(corpus()) if args.cases=='all' else args.cases.split(',')
    if args.steps!='time':
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            list(pool.map(lambda c:qualify(args,c),cases))
        return
    for case in cases:
        for mode in MODES:
            run(args,case,mode,'time')
    with (args.out/'timing.csv').open('w') as stream:
        writer=csv.writer(stream,lineterminator='\n')
        writer.writerow(['case','mode','round','wall_s','cpu_s','rss_mib'])
        for i in range(len(MODES)):
            for case in cases:
                for j in (0,1,5,2,4,3):
                    writer.writerow(run(args,case,MODES[(i+j)%len(MODES)],'time',i+1))
                    stream.flush()


if __name__=='__main__':
    if not __debug__:
        raise RuntimeError('comparisons need Python assertions enabled')
    main()
