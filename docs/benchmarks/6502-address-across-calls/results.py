"""Check linked comparisons, reassemble changed outputs and record placed MIR observations."""
from hashlib import sha256
from pathlib import Path
import csv
import re
import subprocess
import tempfile
from collect import matrix, extras, published, work
from focused import cases


def table(file, header, rows):
    with (work / file).open('w',newline='') as f:
        writer=csv.writer(f,lineterminator='\n')
        writer.writerow(header.split())
        writer.writerows(rows)


def scan(text):
    # This is deliberately looser than the NIR query. Require a single call
    # between consecutive indirect load/store operations in the same block.
    results=[]
    for routine in re.split(r'^routine r\d+ ',text.replace('\r\n','\n'),flags=re.M)[1:]:
        name=routine.split()[0]
        for block in re.finditer(r'^b(\d+).*?:\n((?:  .*\n)+)',routine,re.M):
            ops=block[2].splitlines()
            load=None
            calls=[]
            for j,line in enumerate(ops):
                if re.match(r'^  call ',line):
                    calls.append(j)
                hit=re.search(r'\b(load(?:_indirect)?|store(?:\.b|_indirect)?) \((?:fixed_zp |zp)(\$\w+)\)',line)
                if hit:
                    if hit[1].startswith('store') and load and len(calls)==1:
                        i,pair=load
                        k,=calls
                        setup=[op for op in ops[k+1:j] if 'store.b fixed_zp '+hit[2]+',' in op]
                        results.append([name,block[1],i,k,j,ops[k].split()[1],pair,hit[2],len(setup)])
                    load=(j,hit[2]) if hit[1].startswith('load') else None
                    calls=[]
    return results


def describe(asm, data):
    text=asm.replace('\r\n','\n')
    body=re.search(r'^; ===== PROC FormatDirectoryRow \$([\dA-F]{4})\.\.\$([\dA-F]{4}) ',text,re.M)
    if not body:
        return ['', '']
    addr=int(text.split('global_buffer:\n')[1].split('; $')[1][:4],16)
    pos=addr-0x2c00+6
    return [int(body[2],16)-int(body[1],16),f"{int.from_bytes(data[pos:pos+2],'little'):04X}"]


def verify(text,data):
    with tempfile.TemporaryDirectory() as td:
        asm=Path(td)/'image.asm'
        binary=asm.with_suffix('.xex')
        for eol in ('\n','\r\n'):
            asm.write_bytes(text.replace('\r\n','\n').replace('\n',eol).encode())
            binary.unlink(missing_ok=True)
            subprocess.run(['mads',asm,'-s','-o:'+str(binary)],check=True,capture_output=True)
            assert binary.read_bytes()==data


out=[]
windows=[]
for goal in ('Os','O2','O3'):
    for row in matrix+(extras+list(cases()) if goal=='Os' else []):
        name=row['case']
        old=work/('base-'+goal)/name
        new=work/('read-'+goal)/name
        base,after=[p.with_suffix('.xex').read_bytes() for p in (old,new)]
        if goal=='Os':
            if name in published:
                assert published[name]['final_sha256']==sha256(base).hexdigest(),name
            mir=old.with_suffix('.mir').read_bytes().decode().replace('\r\n','\n')
            found=scan(mir)
            assert found==scan(mir.replace('\n','\r\n'))
            windows.extend([[name,*r] for r in found])
            check=work/'check-Os'/(name+'.xex')
            if name.startswith(('tn','different','write')):
                assert base==check.read_bytes()
        if name.startswith('tn'):
            for side in ('both','reload'):
                assert (work/(side+'-'+goal)/(name+'.xex')).read_bytes()==after,(name,side)
        hashes=[]
        for path,data in ((old,base),(new,after)):
            src=path.with_suffix('.asm').read_bytes().decode().replace('\r\n','\n')
            fields=describe(src,data)
            assert fields==describe(src.replace('\n','\r\n'),data)
            if base!=after:
                verify(src,data)
            hashes.extend([len(data),sha256(data).hexdigest(),*fields])
        group='release' if name in published else 'variant' if name.startswith(('different','write')) else 'additional'
        out.append([group,name,goal,row['origin'],*hashes,len(base)-len(after),base==after])
table('images.csv','set case goal origin base_bytes base_sha256 base_row base_buffer read_bytes read_sha256 read_row read_buffer saved identical',out)
table('windows.csv','case caller block load_op call_op store_op target read_pair store_pair low_setups',windows)
print(len(out),'linked comparisons,',sum(not r[-1] for r in out),'changed,',len(windows),'MIR windows')
