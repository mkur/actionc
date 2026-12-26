"""Rebuild complete trial listings and independently relocate the selected control bytes."""
from hashlib import sha256
import os
import re
import subprocess
from sites import Image, displacement, modes, moved, reference, save, work

opcodes = {0x10: "BPL", 0x30: "BMI", 0x50: "BVC", 0x70: "BVS",
           0x90: "BCC", 0xb0: "BCS", 0xd0: "BNE", 0xf0: "BEQ"}


def encode(kind, target, pc, origin):
    address = origin + target
    if kind == "Relative8":
        return (target-pc-1).to_bytes(1, "little", signed=True)
    if kind == "Word16":
        return address.to_bytes(2, "little")
    assert kind in ("Low8", "High8")
    return bytes([(address if kind == "Low8" else address >> 8) & 255])


def relocated(im, plan, origin):
    changes = {p+1: d for p, (_, d) in plan.items()}
    cuts = {s.jump.pc for s, d in plan.values()}
    data = bytearray(im.code)
    for p, (s, d) in plan.items():
        if s.kind != "second":
            data[p] ^= 0x20
    # Retain all unaffected instruction bytes. Recompute every relocation
    # from its own target identity, including split pointers and relative edges.
    for a, (target, add, kind) in im.fix.items():
        old = encode(kind, target+add, a, im.origin)
        assert old == im.code[a:a+len(old)]
        if a-1 in cuts:
            assert kind == "Word16" and not add
            continue
        if a in changes:
            assert kind == "Relative8" and not add
            target = changes[a]
        assert all(not c <= target < c+3 for c in cuts)
        value = encode(kind, moved(target, cuts)+add, moved(a, cuts), origin)
        data[a:a+len(value)] = value
    for q in sorted(cuts, reverse=True):
        del data[q:q+3]
    assert len(data) == len(im.code)-3*len(plan)
    entry = int.from_bytes(im.xex[-2:], "little") - im.origin
    return (b"\xff\xff"+origin.to_bytes(2, "little")+(origin+len(data)-1).to_bytes(2, "little")
            +data+im.xex[-6:-2]+(origin+moved(entry, cuts)).to_bytes(2, "little"))


def edit(im, text, plan):
    lines = text.splitlines()
    # Inventory comes from the MIR. The listing supplies spelling for MADS only.
    addresses = {}
    for i, line in enumerate(lines):
        if m := re.match(r"^        \S+ .*; \$([0-9A-F]{4}): ", line):
            addresses[int(m[1], 16)-im.origin] = i
    for p, (s, dest) in plan.items():
        pos, jump = addresses[p], addresses[s.jump.pc]
        assert lines[pos].split()[0] == opcodes[im.code[p]]
        assert lines[jump].split()[0] == "JMP.A"
        if dest == s.jump.target:
            target = lines[jump].split()[1]
        else:
            assert dest in im.jumps and im.jumps[dest].target == s.jump.target
            target = f"audit_jump_{dest}"
        op = im.code[p] ^ (0 if s.kind == "second" else 0x20)
        lines[pos] = f"        {opcodes[op]} {target} ; audit"
        lines[jump] = ""
    for dest in {d for s, d in plan.values() if s.jump.target != d}:
        i = addresses[dest]
        assert lines[i].split()[0] == "JMP.A"
        lines[i] = f"audit_jump_{dest}:\n" + lines[i]
    def deferred(m):
        addr = int(m[1], 16)
        assert addr >= len(im.code)
        return f" = ACTIONC_ORIGIN + ${addr-3*len(plan):04X}"
    return re.sub(r" = ACTIONC_ORIGIN \+ \$([\dA-F]{4})", deferred, "\n".join(lines)+"\n")


def assemble(stem, text, newline):
    asm, xex, lab = [stem.with_suffix("."+ext) for ext in ("asm","xex","lab")]
    asm.write_bytes(text.replace("\n", newline).encode())
    xex.unlink(missing_ok=True)
    subprocess.run(["mads", asm, "-s", "-o:"+str(xex), "-t:"+str(lab)], check=True)
    labels = {key: int(value, 16) for value, key in re.findall(
        r"^00\s+([A-F0-9]{4})\s+(\S+)", lab.read_text(), re.M)}
    return xex.read_bytes(), labels


def run_tn(stem, source, labels, im, mode, delta):
    def header(m):
        return f"{m[1]}${labels[m[3].upper()]:04X}{m[2]}{m[3]}:"
    # Inline data precedes code. Update the routine entry comments read by the test hooks.
    source = re.sub(r"^(; ===== PROC \S+ )\$\w+(\.\..+\n)(proc_\w+):", header, source, flags=re.M)
    stem.with_suffix(".asm").write_text(source)
    data = stem.with_suffix(".xex").read_bytes()
    buf = labels["GLOBAL_BUFFER"]-im.origin+6
    end = int.from_bytes(data[buf:buf+2], "little")
    assert end+delta == int.from_bytes(im.xex[buf:buf+2], "little")
    assert labels["PROC_NAVINIT"] == int.from_bytes(data[-2:], "little")
    with stem.with_suffix(".log").open("wb") as stream:
        subprocess.run([work / "runner", stem], stdout=stream, stderr=stream, check=True,
                       env={**os.environ, "ACTIONC_TN_HOME_CYCLES": "1"})
    metrics = re.findall(r"(?:64 files|peak stack|SwapWin|Copy) (\d+)", stem.with_suffix(".log").read_text())
    assert len(metrics) == 6 and metrics[2] == metrics[3]
    timings.append([im.case, mode, f"{end:04X}", *metrics[:3], *metrics[4:]])


def trial(im, mode, plan):
    stem = work / mode / im.case
    stem.parent.mkdir(exist_ok=True)
    text = edit(im, im.listing, plan)
    assert text == edit(im, im.listing.replace("\n", "\r\n"), plan)
    data, labels = assemble(stem, text, "\n")
    assert (data, labels) == assemble(stem, text, "\r\n")
    expected = relocated(im, plan, im.origin)
    if data != expected:
        diffs = [(hex(i+im.origin-6), u, v) for i,(u,v) in enumerate(zip(data,expected)) if u!=v]
        raise AssertionError((im.case, mode, len(data), len(expected), diffs[:10]))
    assert plan or im.xex == data
    shifted = text.replace(f"ACTIONC_ORIGIN = ${im.origin:04X}",f"ACTIONC_ORIGIN = ${im.origin+0x200:04X}")
    assert shifted != text
    other = assemble(work / "shifted", shifted, "\n")[0]
    assert other == relocated(im, plan, im.origin+0x200), (im.case, mode)
    if im.case.startswith("tn"):
        run_tn(stem, text, labels, im, mode, 3*len(plan))
    return len(data), sha256(data).hexdigest()


if __name__ == "__main__":
    trials, timings = [], []
    for case in sorted(reference):
        im = Image(case)
        plans = [("base", {})]+[(mode, im.select(mode)) for mode in modes]
        if not any(g for _, g in plans):
            continue
        done = {}
        for mode, group in plans:
            key = tuple(sorted(group.items()))
            if key not in done:
                done[key] = (mode, *trial(im, mode, group))
            label, size, digest = done[key]
            trials.append([case, mode, label, size, len(im.xex)-size, digest])
        print(case, len(done), flush=True)
    save("trials.csv", "case mode artifact bytes saved sha256", trials)
    save("timings.csv", "case mode arena panel64 peak_stack swap copy256 copy512", timings)
