"""Fail closed on changed control flow, qualification or predictions. Requires a full run."""
from collections import Counter, defaultdict
from pathlib import Path
import sys
from ledger import PRIMARY, MODES, HERE, events, read, save, work
from run import corpus, digest


def decisions(records):
    # Compare every original invocation, including the original owner and reference count.
    signature=[]
    for e in records:
        if e[0] in ('enter','verify','reset'):
            signature.append(e[:-1])
        if e[0]=='leave':
            signature.append(e[2])
        if e[0]=='request':
            signature.append((e[1:5],e[7:10]))
    return signature


def checks(path,case,modes,trace):
    base=path/'base-ref0'
    release=path/'release-ref0'
    ref=events(base)
    assert all((base/f).read_bytes()==(release/f).read_bytes() for f in ('image.xex','listing.asm'))
    for mode in modes:
        variant=path/(mode+'-check0')
        actual=events(variant)
        assert decisions(ref)==decisions(actual),(case,mode)
        for f in ('image.xex','listing.asm','output','err'):
            assert digest(base/f)==digest(variant/f),(case,mode,f)
    info=work(case,'record',events(path/'record-check0'))
    keys='case requests failed hits full sized maps full_walks iterations probes replays finalizations'.split()
    row={k:info[k] for k in keys}
    active=False
    owners=defaultdict(list)
    maps=Counter()
    for event in ref:
        if event[0]=='enter':
            active=True
        elif event[0]=='leave':
            active=False
        elif event[0]=='request':
            if active:
                owners[event[2]].append(event)
            if event[3]:
                maps[event[2]]+=1
    assert max(maps.values(),default=0)<=1
    singles=[v[0] for v in owners.values() if len(v)==1]
    assert all(v[3] for v in singles)
    assert sum(len(v)-1 for v in owners.values())==info['hits']
    row.update(selector_owners=len(owners),map_only=len(singles),
               map_only_ns=sum(v[10] for v in singles))
    row.update(xex_bytes=(base/'image.xex').stat().st_size,xex=digest(base/'image.xex'),
               listing=digest(base/'listing.asm'),result=digest(base/'output'),trace='')
    if trace:
        original=path/'release-trace0'
        for sub,status in [('record-trace0','complete'),('record-truncated0','truncated')]:
            variant=path/sub
            assert digest(variant/'out')==digest(original/'out')
            assert digest(variant/'output')==row['result']
            assert decisions(ref)==decisions(events(variant))
            assert read(variant/'trace/manifest.json')['status']==status
        row['trace']=digest(original/'trace/events.jsonl')
        assert row['trace']==digest(path/'record-trace0/trace/events.jsonl')
    return row


def predict(case,path):
    control=path/'base-ref0'
    probe=path/'base-predict0'
    assert digest(control/'output')==digest(probe/'output')
    rows=events(probe)
    assert decisions(events(control))==decisions(rows)
    selectors=[]
    trials=[]
    parent=None
    current=None
    for v in rows:
        kind=v[0]
        if kind=='parent':
            _,name,parent=v
            assert parent is not None
        elif kind=='pre':
            _,(access,slots),size,score_ns,pre_ns=v
            i=len(trials)
            if parent is None:
                name='products' if i else 'initial'
                if i:
                    parent=i-1
            base=trials[parent] if parent is not None else None
            density=access/max(slots,1)
            pred='' if not base else density>base['accesses']/max(base['slots'],1)
            early='' if not base or not size or not base['pre'] else size<base['pre']
            trials.append(dict(case=case,trial=i,stage=name,parent=parent,accesses=access,slots=slots,
                               pre=size,score_ns=score_ns,pre_ns=pre_ns,density_win=pred,pre_win=early,
                               final=None,accepted=None))
            parent=None
        elif kind=='request' and v[1]=='mod.rs':
            trial=trials[-1]
            assert trial['final'] is None and v[7]
            trial['final']=v[8]+12
        elif kind=='placement':
            _,stage,accepted,before,after=v
            trial=trials[-1]
            assert (stage,before,after)==(trial['stage'],trials[trial['parent']]['final'],trial['final'])
            trial['accepted']=accepted
        elif kind=='enter':
            current=dict(case=case,trial=len(trials)-1,family=v[1],ids='',score_change=None,
                         before_min=None,before_max=None,after_min=None,after_max=None,
                         identify_ns=None,score_ns=None,local_ns=None,accepted=None)
        elif kind=='prediction':
            assert not current['ids']
            _,ids,weight,local,find,scoring,measuring=v
            current.update(ids=' '.join(k[10:-1] for k in ids),score_change=weight,
                           identify_ns=find,score_ns=scoring,local_ns=measuring)
            if local:
                (lo,hi),(newlo,newhi)=local
                current.update(before_min=lo,before_max=hi,after_min=newlo,after_max=newhi)
        elif kind=='result':
            _,changed,index,ok=v
            assert ok and changed==(index==0)
            if current['ids']:
                current['accepted']=changed
            else:
                assert not changed
            selectors.append(current)
            current=None
    actual=(probe/'image.xex').stat().st_size
    for trial in trials[1:]:
        if trial['stage']=='products':
            assert trial==trials[-1]
            # With a tie the strict test necessarily retains the baseline.
            trial['accepted']=trial['final']==actual and actual<trials[trial['parent']]['final']
        assert trial['accepted'] is not None
    assert min(t['final'] for t in trials)==actual
    return selectors,trials


def report(rows,rule,key):
    for group in (True,False):
        subset=[r for r in rows if (r['case'] in PRIMARY)==group and r['accepted'] is not None]
        table=Counter((rule(r),r['accepted']) for r in subset)
        print(key,'primary' if group else 'held',len(subset),'skip win/lose, keep win/lose, abstain',
              *[table[p,a] for p in (False,True) for a in (True,False)],table[None,True]+table[None,False])


def main(root):
    checksums=[]
    selectors=[]
    trials=[]
    for case in corpus():
        path=root/'work'/case
        row=checks(path,case,MODES[2:],case in PRIMARY)
        checksums.append(dict(tree='workspace',**row))
        sel,trial=predict(case,path)
        selectors.extend(sel)
        trials.extend(trial)
    for tree,cases in [('clean',PRIMARY),('extra',['prefer-standalone','prefer-cart'])]:
        for case in cases:
            row=checks(root/tree/case,case,['record'],True)
            checksums.append(dict(tree=tree,**row))
    save(root/'qualification.csv',checksums)
    save(root/'predictions.csv',selectors)
    save(root/'trials.csv',trials)
    report(selectors,lambda r:r['score_change']<0,'weight')
    report(selectors,lambda r:None if r['after_max'] is None else r['after_max']<r['before_max'],'local')
    report(selectors,lambda r:None if r['after_min'] is None else r['after_min']<r['before_max'],'interval')
    placements=[r for r in trials if r['stage']!='products']
    report(placements,lambda r:r['density_win'],'density')
    report(placements,lambda r:r['pre_win'],'pre')
    for s,k in [(selectors,'identify_ns'),(selectors,'score_ns'),(selectors,'local_ns'),
                (trials,'score_ns'),(trials,'pre_ns')]:
        print(k,'total ms',*[round(sum(r[k] or 0 for r in s if (r['case'] in PRIMARY)==g)/1e6,2)
                             for g in (True,False)])


if __name__=='__main__':
    main(Path(sys.argv[1]))
