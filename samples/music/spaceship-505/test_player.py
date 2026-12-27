"""Optional regression test. Requires py65. Tests the 6502 code alone."""
from py65.devices.mpu6502 import MPU
from player import BASE, HERE, build, word
import zlib
import statistics

raw=zlib.decompress((HERE/'stereo.z').read_bytes())
segment=build(raw)
assert segment==(HERE/'stereo.obx').read_bytes()
class Memory(list):
    def __setitem__(self,k,v):
        if isinstance(k,int) and 0xd200<=k<0xd220:
            self.trace.append((k-0xd200,v))
        super().__setitem__(k,v)

def check(ntsc):
    mem=Memory([0]*65536)
    cpu=MPU(memory=mem)
    mem[BASE:BASE+len(segment)-6]=segment[6:]
    mem[0xd014]=15 if ntsc else 1
    def call(addr):
        mem.trace=[]
        mem[0x600:0x603]=bytes([0x20])+word(addr)
        cpu.pc=0x600
        start=cpu.processorCycles
        while cpu.pc!=0x603:
            cpu.step()
            assert cpu.processorCycles-start<1500
        return cpu.processorCycles-start
    call(BASE)
    assert mem.trace==[(1,0),(17,0),(15,3),(31,3)]
    times=[]
    f=0
    for i in range(2*8160*(6 if ntsc else 5)//5):
        cost=call(BASE+3)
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
    assert f==16320 and not any(mem[:256])
    print('NTSC' if ntsc else 'PAL',f,'music ticks, min / mean / max',min(times),round(statistics.mean(times),2),max(times))
check(False)
check(True)
