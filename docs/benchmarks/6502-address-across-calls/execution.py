"""Check the logs of the TN and neutral VM runs. Summarize the observed pointer facts."""
import csv
import re
from collect import work


def read(file, parse):
    src=(work/file).read_bytes().decode().replace('\r\n','\n')
    value=parse(src)
    assert value==parse(src.replace('\n','\r\n')),file
    return value


def vm(text):
    assert 'test result: ok. 1 passed; 0 failed' in text
    parts=re.split(r'(TN(?:DBG)?)\.ACT (ActionCart|Standalone) (Balanced|Size) (\d+) bytes',text)
    assert len(parts)==41
    for_run={}
    for i in range(1,len(parts),5):
        program,runtime,goal,size,block=parts[i:i+5]
        key=program.lower()+('-cart' if runtime=='ActionCart' else '-standalone')
        panels,=re.findall(r'InitPanels 64 files (\d+) cycles',block)
        stack,=re.findall(r'peak stack (\d+) bytes',block)
        a,b=re.findall(r'SwapWin (\d+)',block)
        assert a==b
        small,large=re.findall(r'Copy (\d+)',block)
        for_run[key,'Os' if goal=='Size' else 'O2']=[size,panels,stack,a,small,large]
    return for_run


def facts(text):
    sites=re.split(r'^site MirBlockId\(10\)/',text,flags=re.M)[1:3]
    assert len(sites)==2
    result=[]
    for site in sites:
        heading,*lines=site.splitlines()
        assert 'reviewed=true pair=Some(true)' in heading and 'physical=Some({160})' in heading
        ops=[line for line in lines if line.startswith('  ')]
        before=next(j for j,x in enumerate(ops) if 'Binary { op: Sub' in x)
        call=next(j for j,x in enumerate(ops) if ':: Call {' in x)
        capture=lambda x: len(re.findall(r'\d+: Memory\(',x.split('cells=')[1].split(' retired=')[0]))
        origins=lambda x: re.findall(r'Memory\((\d+)\)',x.split('cells=')[0])
        assert len(origins(ops[call]))==2 and origins(ops[call])==origins(ops[call+1])
        result.append([ops[before].split()[0],capture(ops[before]),capture(ops[before+1]),
                       heading.split()[0],len(origins(ops[call+1])),':: Load {' in ops[call+1]])
    return result


with (work/'timings.csv').open('w',newline='') as stream:
    writer=csv.writer(stream,lineterminator='\n')
    writer.writerow('case goal side bytes panels stack swap copy256 copy512 fixture256'.split())
    images={(r['case'],r['goal']):r for r in csv.DictReader((work/'images.csv').open())}
    for side in ('base','read'):
        for (case,goal),data in read(side+'-vm.log',vm).items():
            assert images[case,goal][side+'_bytes']==data[0]
            writer.writerow([case,goal,side,*data,''])
    assert 'test result: ok. 1 passed; 0 failed' in (work/'fixture.log').read_text()
    fixtures=read('fixture.log',lambda text:re.findall(r'^(\S+) (base|read) (\d+) cycles',text,re.M))
    assert len(fixtures)==16
    for case,side,cycles in fixtures:
        writer.writerow([case,'Os',side,images[case,'Os'][side+'_bytes'],'','','','','',cycles])

with (work/'facts.csv').open('w',newline='') as stream:
    writer=csv.writer(stream,lineterminator='\n')
    writer.writerow('case side sub_op spill_origins_before spill_origins_after call_op pair_origins_after reload'.split())
    for case in ('tn-cart','tndbg-cart'):
        for side in ('check','read'):
            for r in read(f'{side}-Os/{case}.log',facts):
                assert r[1]==2 and r[2]==(2 if side=='read' else 0) and r[-1]==(side=='check')
                writer.writerow([case,side,*r])
