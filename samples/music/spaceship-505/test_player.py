"""Compare the compact player and the Unlimited Bobs VBI with the stereo stream."""
from pathlib import Path
import statistics
import struct
import sys
import zlib

from py65.devices.mpu6502 import MPU
from player import BASE, HERE, action_include, build, word

raw=zlib.decompress((HERE/'stereo.z').read_bytes())
segment=build(raw)
assert segment==(HERE/'stereo.obx').read_bytes()
assert action_include(raw)==(HERE/'stereo.inc').read_text(encoding='ascii')

class Memory(list):
    def __setitem__(self,k,v):
        if isinstance(k,int) and 0xd200<=k<0xd220:
            self.trace.append((k-0xd200,v))
        super().__setitem__(k,v)

def check(ntsc, demo=None):
    mem=Memory([0]*65536)
    cpu=MPU(memory=mem)
    mem[0xd014]=15 if ntsc else 1
    def run(start, stop, limit=1500):
        mem.trace=[]
        cpu.pc=start
        before=cpu.processorCycles
        while cpu.pc!=stop:
            cpu.step()
            assert cpu.processorCycles-before<limit, hex(cpu.pc)
        return cpu.processorCycles-before

    if demo is None:
        mem[BASE:BASE+len(segment)-6]=segment[6:]
        mem[0x600:0x603]=bytes([0x20])+word(BASE)
        run(0x600,0x603)
        assert not any(mem[:256])
        mem[0x601:0x603]=word(BASE+3)
        tick_start,tick_stop=0x600,0x603
    else:
        # Boot the actual XEX up to SETVBV. X/Y supply the installed address.
        image=demo.read_bytes()
        marker,first,last=struct.unpack_from('<HHH',image)
        vbxe=first==0x2000
        assert marker==0xffff
        if vbxe:
            assert first<=last<0x9c00  # ANTIC display list
            # Only the revision and idle status are needed to reach SETVBV.
            # Pixel transfers and scanout are outside this player test.
            mem[0xd640:0xd642]=[0x10,0x26]
        else:
            assert 0x7c00<=first<=last<0xbc00
        payload=image[6:-6]
        assert len(payload)==last-first+1
        assert image[-6:-2]==word(0x2e2)+word(0x2e3)
        mem[first:last+1]=payload
        mem[0x11]=0xff  # BREAK key released
        run(int.from_bytes(image[-2:],'little'),0xe45c,3_000_000 if vbxe else 600_000)
        assert cpu.a==6
        # No foreground frames: even a repeated picture must play a tick.
        tick_start,tick_stop=cpu.x*256+cpu.y,0xe45f

    assert mem.trace==[(1,0),(17,0),(15,3),(31,3)]
    saved_zp=mem[:256]
    saved_sp=cpu.sp
    times=[]
    f=0
    for i in range(2*8160*(6 if ntsc else 5)//5):
        cost=run(tick_start,tick_stop)
        assert cpu.sp==saved_sp
        if ntsc and i%6==5:
            assert not mem.trace
            continue
        k=(f%8160)*11
        expected=[]
        for j,r in enumerate([8,4,5,6,7]):
            expected.extend([(r,raw[k+6+j]),(r+16,raw[k+6+j])])
        expected.extend(zip([0,2,3,16,18,19],raw[k:k+6]))
        assert mem.trace==expected,(i,f,mem.trace,expected)
        f+=1
        times.append(cost)
    assert f==16320 and mem[:256]==saved_zp
    print(demo.name if demo else 'stereo.obx','NTSC' if ntsc else 'PAL',f,
          'music ticks, min / mean / max',min(times),round(statistics.mean(times),2),max(times))

if __name__ == '__main__':
    demos = [Path(p) for p in sys.argv[1:]] or [
        HERE.parents[2]/'unlimited-bobs.xex',
        HERE.parents[2]/'unlimited-bobs-vbxe.xex',
    ]
    for image in [None, *demos]:
        for ntsc in (False, True):
            check(ntsc, image)
