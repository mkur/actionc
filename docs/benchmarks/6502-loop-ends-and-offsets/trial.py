"""Reassemble whole images and independently check all relocation fields."""

import re
from hashlib import sha256
from itertools import pairwise

from inventory import Image, instructions, moved, plans, reference, save, work

# inventory adds the archived audit tools to the search path.
# isort: split
import link

# (listing mnemonic, operand width). Retain names even when co-located.
ops = {
    0x90: ("BCC", 1),
    0xB0: ("BCS", 1),
    0xF0: ("BEQ", 1),
    0xD0: ("BNE", 1),
    0xA6: ("LDX.Z", 1),
    0xAE: ("LDX.A", 2),
    0x86: ("STX.Z", 1),
    0x8E: ("STX.A", 2),
    0xA4: ("LDY.Z", 1),
    0xAC: ("LDY.A", 2),
    0x84: ("STY.Z", 1),
    0x8C: ("STY.A", 2),
    0xB9: ("LDA.A", 2),
    0xBD: ("LDA.A", 2),
    0x91: ("STA", 1),
    0xA8: ("TAY", 0),
    0xE8: ("INX", 0),
    0xC8: ("INY", 0),
    0x88: ("DEY", 0),
}


def project(im, edits, origin):
    def relocate(t):
        assert not any(e.start < t < e.end for e in edits)
        return moved(t, edits)

    data = bytearray(im.code)
    for a, (t, d, k) in im.fix.items():
        old = link.encode(k, t + d, a, im.origin)
        assert old == data[a : a + len(old)]
        if not any(e.start <= a < e.end for e in edits):
            data[a : a + len(old)] = link.encode(k, relocate(t) + d, relocate(a), origin)
    for e in reversed(edits):
        buf = bytearray()
        for op, src in e.instructions:
            width = ops[op][1]
            buf.append(op)
            if src is None:
                assert width == 0
                continue
            if src + 1 in im.fix:
                t, d, k = im.fix[src + 1]
                if op in link.opcodes:
                    assert not d
                    k = "Relative8"
                field = link.encode(k, relocate(t) + d, moved(e.start, edits) + len(buf), origin)
            else:
                assert op not in link.opcodes
                field = im.code[src + 1 : src + 1 + width]
            assert len(field) == width
            buf.extend(field)
        assert e.end - e.start == len(buf) + e.saved
        data[e.start : e.end] = buf
    entry = int.from_bytes(im.xex[-2:], "little") - im.origin
    return (
        b"\xff\xff"
        + origin.to_bytes(2, "little")
        + (origin + len(data) - 1).to_bytes(2, "little")
        + data
        + im.xex[-6:-2]
        + (origin + relocate(entry)).to_bytes(2, "little")
    )


def rewrite(im, edits, text, origin):
    text = text.replace("\r\n", "\n")
    offsets = instructions(text, im.origin)
    lines = text.splitlines()
    # MUSIC's inline ANTIC display list is printed as instructions.
    # Three numeric branch operands have no relocation. Keep those data
    # bytes literal in the shifted trial only. Check native text as emitted.
    if origin != im.origin:
        for pc, (i, asm) in offsets.items():
            if asm.startswith(".BYTE $") and pc in im.fix:
                # The high byte of DL15's final self-pointer was printed as a literal.
                t, d, k = im.fix[pc]
                assert k == "High8" and not d and im.fix[pc - 1] == (t, 0, "Low8")
                assert "proc_DL15:" in lines and im.lines[pc - 2][1] == "EOR (<(proc_DL15),X)"
                lines[i] = "        .BYTE >(proc_DL15)"
            if re.fullmatch(r"B[A-Z]{2} \$[\dA-F]{4}", asm):
                assert pc + 1 not in im.fix and im.code[pc] in link.opcodes
                assert any(
                    b["ops"] and b["ops"][0].startswith("MachineBlock ") and b["start"] <= pc < b["end"]
                    for b in im.blocks.values()
                )
                lines[i] = "        .BYTE " + ",".join("$" + format(v, "02X") for v in im.code[pc : pc + 2])
    for e in edits:
        body = []
        for op, src in e.instructions:
            asm = ops[op][0]
            if src is not None:
                operand = offsets[src][1].split()[1]
                if op == 0xBD:
                    assert operand.endswith(",Y")
                    operand = operand[:-1] + "X"
                asm += " " + operand
            body.append("        " + asm)
        for pc in range(e.start, e.end):
            if pc in offsets:
                lines[offsets[pc][0]] = ""
        lines[offsets[e.start][0]] = "\n".join(body)

    def equate(m):
        pos = int(m[1], 16)
        assert not any(e.start < pos < e.end for e in edits)
        return " = ACTIONC_ORIGIN + $" + format(moved(pos, edits), "04X")

    text = re.sub(r" = ACTIONC_ORIGIN \+ \$([\dA-F]{4})", equate, "\n".join(lines) + "\n")
    old = "ACTIONC_ORIGIN = $" + format(im.origin, "04X")
    assert text.count(old) == 1
    return text.replace(old, "ACTIONC_ORIGIN = $" + format(origin, "04X"))


def trial(im, mode, edits):
    assert all(a.end <= b.start for a, b in pairwise(edits))
    stem = work / mode / im.case
    stem.parent.mkdir(exist_ok=True)
    digests = []
    for origin in [im.origin, im.origin + 512]:
        out = stem if origin == im.origin else work / "shifted"
        text = rewrite(im, edits, im.listing, origin)
        assert text == rewrite(im, edits, im.listing.replace("\n", "\r\n"), origin)
        data, lab = link.assemble(out, text, "\n")
        assert (data, lab) == link.assemble(out, text, "\r\n")
        assert data == project(im, edits, origin), (im.case, mode, origin)
        assert len(data) == len(im.xex) - sum(e.saved for e in edits)
        digests.append(sha256(data).hexdigest())
        if origin == im.origin:
            assert edits or im.xex == data
            if im.case.startswith("tn"):
                link.run_tn(out, text, lab, im, mode, len(im.xex) - len(data))
    return [im.case, mode, len(data), *digests]


if __name__ == "__main__":
    link.timings = []
    totals, artifacts = [], []
    for case in reference:
        im = Image(case)
        all_plans = plans(im)
        seen = {}
        for mode, edits in all_plans.items():
            if edits not in seen:
                artifacts.append(trial(im, mode, edits))
                seen[edits] = mode
        totals.append(
            [
                case,
                len(im.xex),
                im.back,
                im.byte,
                len(im.loops),
                len(im.indices),
                *(sum(e.saved for e in v) for k, v in all_plans.items() if k != "base"),
            ]
        )
        print(case, len(seen), flush=True)
    save(
        "images.csv",
        "case bytes backward byte_updates guarded offsets_scanned " + " ".join(list(all_plans)[1:]),
        totals,
    )
    save("artifacts.csv", "case mode bytes sha256 shifted_sha256", artifacts)
    save("timings.csv", "case mode arena panel64 peak_stack swap copy256 copy512", link.timings)
