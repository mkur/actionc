"""Export Spaceship 505 as an Action! data module and a legacy fixed-address OBX."""
import argparse
from pathlib import Path
import struct
import sys
import zlib

BASE = 0x9C00
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "tools/pokey-stream"))
from pack import action_module, pack, write_module

MODULE = HERE.parent / 'spaceship505.act'
CREDIT = 'Spaceship 505 by Zzzax (Sebastiaan Lentfert).'


def word(x):
    return struct.pack('<H', x)


def assemble(song):
    """Keep the original fixed-address OBX export reproducible."""
    data = bytearray()
    labels, refs = {}, []
    def label(name):
        labels[name] = len(data)
    def emit(*values):
        data.extend(values)
    def address(name, add=0, part=None):
        # Operands use both bytes. The lookup tables store low and
        # high bytes separately, so they also need relocation information.
        refs.append((len(data), name, add, part))
        emit(0)
        if part is None:
            emit(0)
    def op(code, dest, add=0):
        emit(code)
        if isinstance(dest, str):
            address(dest, add)
        else:
            emit(*word(dest))
    notes, patterns, orders = song.banks, song.patterns, song.orders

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
    for name,n in [('step',8),('pos',song.positions)]:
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
                address('patterns', 8*i, h)
    for g,bank in enumerate(notes):
        label('base'+str(g))
        for note in bank:
            data.extend(note)
        for h in range(2):
            label(f'bank{g}_{h}')
            for i in range(len(bank)):
                address('base'+str(g), 12*i, h)
    return data, labels, refs


def build(song):
    data, labels, refs = assemble(song)
    for offset, name, add, part in refs:
        value = word(BASE + labels[name] + add)
        if part is None:
            data[offset:offset+2] = value
        else:
            data[offset] = value[part]
    end = BASE + len(data) - 1
    assert end < 0xbc00
    return b'\xff\xff' + word(BASE) + word(end) + data


def export(raw, check):
    song = pack(raw)
    segment = build(song)
    obx = HERE / 'stereo.obx'
    if check:
        if not obx.is_file() or segment != obx.read_bytes():
            raise ValueError(f"{obx} is missing or stale")
    else:
        obx.write_bytes(segment)
    write_module(MODULE, action_module(song, 'MUSIC.SPACESHIP505', CREDIT), check)
    return segment


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    try:
        export(zlib.decompress((HERE / 'stereo.z').read_bytes()), args.check)
    except ValueError as error:
        parser.error(str(error))
