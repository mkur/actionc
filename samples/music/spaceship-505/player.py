"""Lossless 6502 player generator for the 8160-tick stereo Spaceship 505 conversion."""
from pathlib import Path
import struct
import zlib

BASE = 0x9C00
HERE = Path(__file__).resolve().parent
def word(x):
    return struct.pack('<H', x)

def build(raw):
    assert len(raw) == 8160 * 11
    data = bytearray()
    labels, refs = {}, []
    def label(name):
        labels[name] = BASE + len(data)
    def emit(*values):
        data.extend(values)
    def op(code, dest, add=0):
        if isinstance(dest, str):
            refs.append((len(data)+1, dest, add))
            dest = 0
        emit(code, *word(dest))
    # Each stream = 85 positions of 8 steps, each step = 12 ticks.
    # Split the register columns into two groups to keep note IDs in one byte.
    notes = [{}, {}]
    patterns = {}
    orders = []
    for c in range(11):
        col = raw[c::11]
        bank = notes[c//6]
        ids = []
        for j in range(0, len(col), 12):
            ids.append(bank.setdefault(col[j:j+12], len(bank)))
        order = []
        for j in range(0, len(ids), 8):
            seq = bytes(ids[j:j+8])
            order.append(patterns.setdefault(seq, len(patterns)))
        orders.append(order)

    op(0x4c,'init')
    op(0x4c,'tick')
    for s in ['phase','step','pos','rate','region']:
        label(s)
        emit(0)
    label('init')
    emit(0xa9,0)
    for s in ['phase','step','pos','rate',0xd201,0xd211]:
        op(0x8d,s)
    emit(0xa9,3)
    op(0x8d,0xd20f)
    op(0x8d,0xd21f)
    op(0xad,0xd014)                  # GTIA PAL bits 1..3
    emit(0x29,14)
    op(0x8d,'region')
    emit(0x60)
    label('tick')
    op(0xad,'region')
    emit(0xf0,16)                     # PAL proceeds every VBI
    op(0xee,'rate')
    op(0xad,'rate')
    emit(0xc9,6,0xd0,6,0xa9,0)
    op(0x8d,'rate')
    emit(0x60)                        # skip every sixth NTSC VBI
    op(0xac,'phase')
    emit(0xf0,3)
    op(0x4c,'out')
    op(0xae,'step')
    emit(0xf0,3)
    op(0x4c,'notes')
    op(0xae,'pos')
    for c in range(11):               # once per 96 frames
        for h in range(2):
            op(0xbd,f'order{c}_{h}')
            op(0x8d,f'pattern{c}',1+h)
    emit(0xa2,0)
    label('notes')
    for c in range(11):               # once per 12 frames
        label(f'pattern{c}')
        op(0xbc,0)                    # LDY abs,X with patched pattern address
        for h in range(2):
            op(0xb9,f'bank{c//6}_{h}')
            op(0x8d,f'reg{c}',1+h)
    emit(0xa0,0)
    label('out')
    regs = [0,2,3,16,18,19,8,4,5,6,7]
    for c in [6,7,8,9,10,0,1,2,3,4,5]:
        label(f'reg{c}')
        op(0xb9,0)                    # LDA abs,Y with patched note address
        op(0x8d,0xd200+regs[c])
        if c>=6:
            op(0x8d,0xd210+regs[c])
    emit(0xc8,0xc0,12,0xf0,4)
    op(0x8c,'phase')
    emit(0x60,0xa0,0)
    op(0x8c,'phase')
    for name,n in [('step',8),('pos',85)]:
        op(0xee,name)
        op(0xad,name)
        emit(0xc9,n,0xf0,1,0x60)
        op(0x8c,name)
    emit(0x60)
    label('patterns')
    for seq in patterns:
        data.extend(seq)
    for c,order in enumerate(orders):
        for h in range(2):
            label(f'order{c}_{h}')
            for i in order:
                emit(word(labels['patterns']+8*i)[h])
    for g,bank in enumerate(notes):
        label('base'+str(g))
        for note in bank:
            data.extend(note)
        for h in range(2):
            label(f'bank{g}_{h}')
            for i in range(len(bank)):
                emit(word(labels['base'+str(g)]+12*i)[h])
    for offset,name,add in refs:
        data[offset:offset+2] = word(labels[name]+add)
    end = BASE + len(data) - 1
    assert end < 0xbc00
    return b'\xff\xff' + word(BASE) + word(end) + data

if __name__ == '__main__':
    seg = build(zlib.decompress((HERE/'stereo.z').read_bytes()))
    print(f'Player uses {len(seg)-6} bytes at ${BASE:04X}-${BASE+len(seg)-7:04X}')
    (HERE/'stereo.obx').write_bytes(seg)
