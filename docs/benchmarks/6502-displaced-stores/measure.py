"""Re-link candidate pointer stores with the existing independent relocation check."""

import csv
import json
from collections import Counter
from hashlib import sha256

from py65.devices.mpu6502 import MPU
from scan import reference, save, work

# isort: split
import trial
from inventory import Edit, Image, instructions

trial.ops.update(
    {
        0xA0: ("LDY", 1),
        0xA5: ("LDA.Z", 1),
        0x85: ("STA.Z", 1),
        0xB1: ("LDA", 1),
        0xAD: ("LDA.A", 2),
        0x29: ("AND", 1),
    }
)
trial.link.timings = []


class Control(Image):
    def __init__(self, case, source):
        self.case = case
        path = work / source / case
        self.xex = path.with_suffix(".xex").read_bytes()
        if source == "images":
            assert sha256(self.xex).hexdigest() == reference[case]["sha256"]
        self.listing = path.with_suffix(".asm").read_text()
        j = json.loads(path.with_suffix(".json").read_bytes())
        self.origin = j["origin"]
        self.lines = instructions(self.listing, self.origin)
        self.code = bytes(j["bytes"])
        assert self.code == self.xex[6:-6]
        self.fix = {a: (t, d, k) for a, w, t, d, k in j["fixups"]}
        self.pins = Counter(t + d for t, d, k in self.fix.values())
        self.pins[int.from_bytes(self.xex[-2:], "little") - self.origin] += 1
        self.blocks = {(b["r"], b["block"]): b for b in j["blocks"]}
        self.spans = {(r, b, i): (p, q) for r, b, i, p, q in j["spans"]}


def candidates(im, source):
    c = im.code
    ((b, i),) = [
        (b, i)
        for b in im.blocks.values()
        for i, s in enumerate(b["ops"])
        if s.startswith("AdvanceAddress ")
        and "scale: 1 }" in s
        and any(
            o.startswith("StoreIndirect ")
            and s.split("consumer: ")[1].split(", index:")[0] in o
            for o in b["ops"][i + 1 :]
        )
    ]
    p, _ = im.span(b, i)
    k = next(
        k
        for k in range(i + 1, len(b["ops"]))
        if b["ops"][k].startswith("StoreIndirect ")
    )
    _, z = im.span(b, k)
    assert not b["after"][k]
    im.flags = b["flags"]
    assert im.flags[0] == im.flags[1], (im.case, source, im.flags)

    def plan(mode, a, saved, *ops):
        assert not any(im.pins[x] for x in range(a + 1, z))
        return Edit(a, z, mode, saved, ops)

    if b["name"] == "StrR":
        assert c[p - 3] == 0x20 and c[p : p + 12] == bytes.fromhex(
            "1865ac85aca90065ad85adad"
        )
        assert c[p + 14 : z] == bytes.fromhex("297fa00091ac")
        yield plan(
            "mask", p, 12, (0xA8, None), (0xAD, p + 11), (0x29, p + 14), (0x91, z - 2)
        )
    elif "FILLPAGE" in b["name"]:
        a = p - 2
        assert c[a:z] == bytes.fromhex(
            "a5e51865aa85aaa90065ab85aba5e285aca5e385ada5e61865ac85aca90065ad85ada000b1aca00091aa"
        )
        # Keep the original load order in the first experiment. The second
        # defers di until after the source read, retaining both base captures.
        yield plan(
            "src",
            p + 19,
            13,
            (0xA4, p + 19),
            (0xB1, z - 6),
            (0xA0, z - 4),
            (0x91, z - 2),
        )
        yield plan(
            "defer",
            a,
            26,
            (0xA5, p + 11),
            (0x85, p + 13),
            (0xA5, p + 15),
            (0x85, p + 17),
            (0xA4, p + 19),
            (0xB1, z - 6),
            (0xA4, a),
            (0x91, z - 2),
        )
    else:
        dst = 2 if b["name"] == "Handle" and source != "count" else 0
        src = 2 if source == "count" else 0
        a = p - 2 - (3 if dst else 0)
        r = p + 11
        t = r + 2 + src
        assert c[a] == 0xA5 and c[a + 2 : p] == (
            bytes.fromhex("38e902") if dst else b""
        )
        assert c[p:r] == bytes.fromhex("1865aa85aaa90065ab85ab")
        assert c[r : t + 1] == bytes([0xA4, c[a + 1]]) + bytes([0xC8]) * src + b"\xb9"
        assert c[t + 3 : z] == bytes.fromhex("a00091aa")
        assert (
            b["ops"][i - 1 - bool(dst)].replace("dst: Reg(A)", "dst: Reg(Y)")
            == b["ops"][i + 1]
        )
        steps = ((0x88, None),) * dst
        prefix = "" if source == "images" else source + "_"
        yield plan(
            prefix + "both",
            a,
            14 if dst else 13,
            (0xA4, a),
            (0xA6, r),
            *((0xE8, None),) * src,
            (0xBD, t),
            *steps,
            (0x91, z - 2),
        )
        if not src:
            yield plan(
                prefix + "pair",
                a,
                16 if dst else 15,
                (0xA4, r),
                (0xB9, t),
                *steps,
                (0x91, z - 2),
            )


def execute(im, e, data, new, v, base, change):
    ram = bytearray(65536)
    cpu = MPU(memory=ram)
    start = cpu.pc = im.origin + e.start
    stop = im.origin + e.end - (e.saved if new else 0)
    ram[im.origin : im.origin + len(data)] = data
    cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p = v, 0x71, 0x49, 0xF5, 0x67
    ram[0xAA:0xAC] = base.to_bytes(2, "little")
    addr = base + v
    mutate = None
    if e.form == "mask":
        ram[0xAC:0xAE] = base.to_bytes(2, "little")
        assert ram[start - 3] == 0x20
        helper = int.from_bytes(ram[start - 2 : start], "little")
        assert ram[helper + 10] == 0xAD and ram[helper + 13] == 0x60
        # The outlined helper has already loaded i into A.
        pos = start + (1 if new else 11)
        assert ram[pos] == 0xAD
        ram[int.from_bytes(ram[pos + 1 : pos + 3], "little")] = v ^ 0x59
        expected = (v ^ 0x59) & 127
    elif e.form in ("src", "defer"):
        src = 0x65FD
        si = (17 * v + 43) & 255
        ram[0xE2:0xE4] = src.to_bytes(2, "little")
        ram[0xE5], ram[0xE6] = v, si
        ram[src : src + 256] = bytes(range(256))
        if e.form == "src":
            ram[0xAA:0xAC] = addr.to_bytes(2, "little")
            ram[0xAC:0xAE] = src.to_bytes(2, "little")
        expected = si
    else:
        d = 2 if im.case.startswith("tn") and not e.form.startswith("count_") else 0
        s = 2 if e.form.startswith("count_") else 0
        addr = base + ((v - d) & 255)
        loc = ram[start + 1]
        ram[loc] = v
        pos = stop - (5 + d if new else 7)
        assert ram[pos] in (0xB9, 0xBD)
        src = int.from_bytes(ram[pos + 1 : pos + 3], "little")
        assert src + 256 <= start
        ram[src : src + 256] = bytes(x ^ 0x5A for x in range(256))
        expected = (((v ^ (128 if change else 0)) + s) & 255) ^ 0x5A
        if change:
            mutate = start + 2 if new else pos - 2 - s
    # Compare against a model of the one application write, independently of
    # relocation and of the dead compiler scratch and arithmetic flags.
    wanted = ram.copy()
    wanted[addr] = expected
    for _ in range(32):
        if cpu.pc == stop:
            break
        if cpu.pc == mutate:
            ram[loc] ^= 128
            wanted[loc] ^= 128
            mutate = None
        cpu.step()
    assert cpu.pc == stop and mutate is None and cpu.sp == 0xF5
    assert cpu.a == expected and cpu.p & 0x3C == 0x24
    if not e.form.endswith("both"):
        assert cpu.x == 0x71
    ram[0xAA:0xAE] = wanted[0xAA:0xAE]
    assert ram == wanted
    return cpu.processorCycles


rows = []
cycles = []
for r in csv.DictReader((work / "addresses.csv").open()):
    if r["kind"] != "AdvanceAddress" or r["consumer"] != "StoreIndirect":
        continue
    case = r["case"]
    for source in ["images", "bound", "count"] if case.startswith("tn") else ["images"]:
        im = Control(case, source)
        for e in candidates(im, source):
            mode = e.form
            print(case, mode, flush=True)
            result = trial.trial(im, mode, [e])
            linked = (work / mode / (case + ".xex")).read_bytes()[6:-6]
            rows.append(
                [
                    case,
                    source,
                    mode,
                    im.pc(e.start),
                    e.end - e.start,
                    e.saved,
                    len(im.xex),
                    result[2],
                    *im.flags,
                    *result[3:],
                ]
            )
            for change in [False, True] if mode.endswith("both") else [False]:
                deltas = Counter()
                for base in (0x7100, 0x71FD, 0x70FF):
                    for v in range(256):
                        old = execute(im, e, im.code, False, v, base, change)
                        new = execute(im, e, linked, True, v, base, change)
                        deltas[new - old] += 1
                for delta, n in sorted(deltas.items()):
                    cycles.append([case, mode, int(change), delta, n])
save(
    "trials.csv",
    "case source mode pc before saved control bytes entry_cv trial_cv native_sha256 shifted_sha256",
    rows,
)
save("cpu.csv", "case mode changed_index cycles_delta pairs", cycles)
print(len(rows), "linked trials", sum(r[-1] for r in cycles), "paired executions")
