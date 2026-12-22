"""Reconcile production traces, the independent equality census and the control runs."""
from pathlib import Path
import csv
import json
import sys
from collections import defaultdict
from run import HERE, MODES, PRIMARY, digest

FIELDS = 'verify_ns layout_ns map_ns write_ns finalize_ns package_ns iterations probes replays finalizations packages visits branch_tails'.split()
TRIALS = {
    'robot-standalone': ('initial','parameters','cross-call','products'),
    'tn-cart': ('initial','cross-call'),
}
FAMILIES = {
    'RecordBases':'record_bases', 'RegisterCopies':'register_copies',
    'PointerRetention':'pointer_retention','PointerPromotion':'pointer-promotion',
    'PointerBytePlusOne':'pointer_byte_plus_one','PointerLoadSharing':'pointer_load_sharing',
    'ArgumentXForwarding':'argument_staging/x_forwarding','WordLoadSharing':'word_load_sharing',
    'CheckedRanges':'pointer_retention/checked_ranges',
}


def save(path,rows):
    with path.open('w') as f:
        writer=csv.DictWriter(f, fieldnames=rows[0],lineterminator='\n')
        writer.writeheader()
        writer.writerows(rows)


def read(path):
    return json.loads(path.read_text())


def trace_calls(path):
    parents={}
    decisions={}
    calls=[]
    selectors=[]
    for line in path.open():
        e=json.loads(line)
        a,d=e['attempt'],e['data']
        if e['kind']=='selection':
            decisions[a]=d
        if e['kind']!='attempt-start':
            continue
        parents[a]=d
        if d['stage'] in FAMILIES.values():
            selectors.append((a,d['stage']))
        if d['stage']=='emission':
            caller=d['parent']
            request=parents[caller]
            if request['stage']=='emission-request':
                caller=request['parent']
            purpose=request['purpose']
            if purpose=='pipeline-attempt':
                assert parents[caller]['stage']=='word_load_sharing'
                purpose='physical-map'
            calls.append((a,caller,parents[caller]['stage'],purpose))
    return iter(calls),iter(selectors),decisions


def events(path):
    return read(path/'events.json')


def work(case,mode,records):
    req=[e for e in records if e[0]=='request']
    counts=dict(zip(FIELDS,records[-1][-1]))
    writes=sum(not e[5] and not e[6] for e in req)
    measured=sum(not e[5] and e[6] for e in req)
    probes=counts['probes']-counts['replays']
    buffers=writes+(probes if mode not in ('count','record') else 0)
    assert sum(e[9] for e in req if not e[5])<=counts['visits']
    return dict(case=case,mode=mode,requests=len(req),failed=sum(not e[7] for e in req),
                hits=sum(e[5] for e in req),full=writes,sized=measured,
                maps=sum(e[3] for e in req),full_walks=writes+measured+probes,
                byte_buffers=buffers,**counts)


def compare(case,base):
    release=base/'release-trace0'
    trace=base/'record-trace0'
    for fname in ('out','trace/events.jsonl'):
        assert digest(release/fname)==digest(trace/fname),(case,fname)
    assert read(release/'trace/manifest.json')['status']=='complete'
    assert read(base/'record-truncated0/trace/manifest.json')['status']=='truncated'
    audit=HERE.parent/'6502-emission-reuse'
    short=case.split('-')[0]
    with (audit/(short+'.csv')).open() as f:
        previous=list(csv.DictReader(f))
    identity=read(audit/'identity.json')['artifacts_sha256'][short]
    for file,key in [('image.xex','xex'),('listing.asm','asm'),('output','result')]:
        assert digest(base/'base-ref0'/file)==identity[key]
    ordinary=events(base/'base-ref0')

    def signature(seq):
        return [(e[1:5],e[7:10]) for e in seq if e[0]=='request']
    for other in ['record-trace0','record-truncated0']+[m+'-check0' for m in MODES[2:]]:
        assert signature(ordinary)==signature(events(base/other)),(case,other)
    calls,selectors,decisions=trace_calls(release/'trace/events.jsonl')
    census=iter(previous)
    requests=[]
    families=[]
    family=None
    owners=defaultdict(list)
    stage=0
    prev=[0]*len(FIELDS)
    for e in ordinary:
        kind=e[0]
        if kind in ('verify','request'):
            row=next(census)
            assert int(row['stage'])==stage
        if kind=='verify':
            assert row['phase']==e[1] and int(row['bound'])==e[2] and int(row['origin'])==e[3] and e[4]
        elif kind=='reset':
            stage+=1
        elif kind=='enter':
            name=e[1]
            attempt,family=next(selectors)
            assert family==FAMILIES[name]
            start=e[-1]
            first=len(requests)
        elif kind=='leave':
            result=decisions.get(attempt,{})
            delta=[a-b for a,b in zip(e[-1],start)]
            families.append(dict(case=case,trial=TRIALS[case][stage-1],selector=family,
                attempt=attempt,requests=len(requests)-first,owners=len(owners[attempt]),
                returned=e[2],decision=result.get('outcome','no selection'),
                accepted=' '.join(map(str,result.get('accepted_routines',[]))),
                rejected=' '.join(map(str,result.get('rejected_routines',[]))),
                elapsed_ns=e[1],outside_measured_ns=e[1]-sum(delta[:6]),**dict(zip(FIELDS,delta))))
            family=None
        elif kind=='request':
            _,site,owner,physical,refs,hit,count,ok,size,nr,elapsed,totals=e
            event,caller,source,purpose=next(calls)
            assert site==row['site'].split(':')[0] and physical==(row['request']=='physical')
            assert len(row['references'].split())==refs and ok
            if family:
                assert source==family and name==row['selector'] and attempt==caller
            else:
                assert not row['selector']
            if owner not in owners[caller]:
                owners[caller].append(owner)
            rank=owners[caller].index(owner)
            role=('baseline','proposal','filtered')[rank] if family or source in (
                'captured_comparisons','late-private-store-cleanup') else purpose
            if source=='final-emission':
                role='winner' if stage==len(TRIALS[case]) else 'intermediate'
            requests.append(dict(case=case,trial=TRIALS[case][stage-1],attempt=event,
                caller=caller,source=source,purpose=purpose,owner=owner,role=role,
                event=row['event'],program=row['program'],references=row['references'],
                segment_bytes=size,routines=nr,elapsed_ns=elapsed,
                **{k:totals[i]-prev[i] for i,k in enumerate(FIELDS) if i in (1,2,3,6,7,11)}))
        prev=e[-1]
    assert next(calls,None)==next(selectors,None)==next(census,None)==None
    assert len(requests)==read(release/'trace/manifest.json')['work']['emission_invocations']
    return requests,families


def main(workdir):
    calls,passes,counts=[],[],[]
    for name in PRIMARY:
        case=workdir/name
        req,sel=compare(name,case)
        calls.extend(req)
        passes.extend(sel)
        for mode in MODES[1:]:
            records=events(case/(mode+('-ref0' if mode=='base' else '-check0')))
            counts.append(work(name,mode,records))
    for f,data in [('requests',calls),('selectors',passes),('work',counts)]:
        save(workdir/(f+'.csv'),data)
        print(f,len(data))


if __name__=='__main__':
    main(Path(sys.argv[1]))
