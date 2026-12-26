"""Execute actual linked windows from the call through both reads, including caller stores."""
from py65.devices.mpu6502 import MPU
from listings import images, modes, parse, work
import re


class Window:
    def __init__(self, path):
        data = path.with_suffix(".xex").read_bytes()
        lo = int.from_bytes(data[2:4], "little")
        hi = int.from_bytes(data[4:6], "little")
        self.ram = bytearray(65536)
        self.ram[lo:hi+1] = data[6:-6]
        self.cpu = MPU(memory=self.ram)
        self.labels = {key: int(value, 16) for value, key in re.findall(
            r"^00\s+([A-F0-9]{4})\s+(\S+)", path.with_suffix(".lab").read_text(), re.M)}

    def run(self, number, cell, index, base, lo, hi, stack=False):
        cpu, ram = self.cpu, self.ram
        here = self.labels[f"AUDIT_START_{number}"]
        end = self.labels[f"AUDIT_STOP_{number}"]
        address = (base + index * 2) & 65535
        assert ram[here] == 0x20
        ram[cell:cell+2] = base.to_bytes(2, "little")
        ram[0xab:0xaf] = bytes([0x33, 0x55, 0x55, 0xcc])
        ram[0x100:0x200] = bytes([0x55]) * 256
        ram[address], ram[(address+1) & 65535] = lo, hi
        cpu.pc, cpu.sp, cpu.a, cpu.x, cpu.y = here, 1, index, index ^ 0x53, index ^ 255
        cpu.p, cpu.processorCycles = 0x30 | (index & 0xc7), 0
        events, returns = [], []
        for _ in range(32):
            if cpu.pc == end:
                break
            opcode = ram[cpu.pc]
            if opcode == 0x20:
                assert cpu.sp == 1
                returns.append(cpu.pc+2)
            if opcode == 0xb1:
                assert ram[cpu.pc+1] == 0xac
                operand = (ram[0xac] + 256*ram[0xad] + cpu.y) & 65535
                events.append(("read", operand, ram[operand]))
            if opcode in (0x85, 0x8d, 0x86, 0x8e):
                target = ram[cpu.pc+1] + (256*ram[cpu.pc+2] if opcode >= 0x8d else 0)
                if target not in (0xac, 0xad):
                    value = cpu.x if opcode in (0x86, 0x8e) else cpu.a
                    events.append(("write", target, value))
            cpu.step()
        assert cpu.pc == end and cpu.sp == 1
        assert ram[0x100:0x102] == returns[-1].to_bytes(2, "little")
        assert ram[0x102:0x200] == bytes([0x55]) * 254
        assert ram[0xab:0xaf] == bytes([0x33, base & 255, ((base >> 8)+(index >> 7)) & 255, 0xcc])
        if not stack:
            assert sum(e[0] == "read" for e in events) == 2
        return (cpu.a, cpu.x, cpu.y, cpu.p), events, cpu.processorCycles


def check(name, groups):
    versions = {m: Window(work / m / name) for m in modes
                if (work / m / (name+".xex")).exists()}
    count = 0
    for _, base, _, sites in groups.values():
        for number, routine, kind, stores in sites:
            if kind == "write":
                continue
            cell = versions["base"].labels[base.upper()]
            assert all(v.labels[base.upper()] == cell for v in versions.values())
            for i in range(256):
                lo, hi = i ^ 0x55, (i*37 + 3) & 255
                for table in (0x7000, 0x70ff, 0xffff-2*i):
                    addr = (table+2*i) & 65535
                    results = {m: v.run(number, cell, i, table, lo, hi) for m,v in versions.items()}
                    count += len(results)
                    regs, events, cycles = results["base"]
                    order = [("read", addr, lo), ("read", (addr+1) & 65535, hi)]
                    if kind == "high":
                        assert events == order[::-1] and regs[:3] == (lo, hi, 2*i & 255)
                    else:
                        assert events[::len(stores)+1] == order
                        assert [e[2] for e in events[1:-1]] == [lo]*len(stores)
                        assert regs[:3] == (hi, i ^ 0x53, (2*i+1) & 255)
                    for m, (actual, trace, elapsed) in results.items():
                        if m == "delay" and kind == "low":
                            assert actual == (regs[0], lo, *regs[2:])
                            assert trace == order + events[1:-1] and elapsed == cycles+2
                        else:
                            assert actual == regs and trace == events
                            assert elapsed == cycles + (12 if m == "suffix" and kind == "high" else 0)
            if name == "tn-cart" and routine == "SetWin" and kind == "low":
                # The first store aliases the unread high byte of the pointee.
                p = versions["base"].labels["GLOBAL_S"] - 1
                for m, v in versions.items():
                    regs, _, _ = v.run(number, cell, 0, p, 0x35, 0x72)
                    assert regs[0] == (0x72 if m == "delay" else 0x35)
                print("alias counterexample", name, routine, number)
            if name == "tn-cart" and routine == "Path" and kind == "high":
                # An existing Scale2 call already touches the two free bytes.
                for m, v in versions.items():
                    regs, _, _ = v.run(number, cell, 0, 0x100, 0x35, 0x72, stack=True)
                    pushed = v.labels[f"AUDIT_START_{number}"] + (5 if m == "suffix" else 2)
                    assert regs[0] + 256*regs[1] == pushed != 0x7235
                    print("page one", m, hex(pushed))
    print(name, count)
    return count


if __name__ == "__main__":
    total = sum(check(p.stem, parse(p.read_text())) for p in sorted(images.glob("*.asm"))
                if (work / "base" / p.name).exists())
    print(total, "linked window runs")
