"""Check the production matrix against independent edits of the archived control."""
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.append("docs/benchmarks/6502-address-across-calls")
from collect import matrix, extras, options
from inventory import Image, moved, plans, reference, save, work
from trial import link, project
from check import check


def relocated_map(im, edits, text):
    # The map prints routine and machine entries, signatures and runtime bindings.
    # Absolute OS and cartridge bindings remain fixed.
    def address(m):
        pos = int(m[1], 16) - im.origin
        if not 0 <= pos < len(im.code):
            return m[0]
        return "$" + im.pc(moved(pos, edits))

    return re.sub(r"\$([0-9A-F]{4})\b", address, text)


def deferred(text, start):
    return {name: int(offset, 16) for name, offset in re.findall(
        r"^(\w+) = ACTIONC_ORIGIN \+ \$([0-9A-F]{4})$", text, re.M
    ) if int(offset, 16) >= start}


def selected(im):
    general = plans(im)["general"]
    if im.case.startswith(("tn-", "tndbg-")):
        # Removing the incoming-A addition in Init exposes the V input
        # at a nested call. Check that the emitted bytes retain that site.
        excluded, = [e for e in general if e.form == "step" and any(
            b["name"] == "Init" and b["start"] <= e.start < b["end"]
            for b in im.blocks.values()
        )]
        assert excluded.saved == 2
        return tuple(e for e in general if e != excluded)
    return general


def shifted(im):
    row = next(r for r in matrix + extras if r["case"] == im.case)
    flags = options(dict(row, origin=hex(im.origin + 512)), "Os")
    path = work / "fresh.xex"
    subprocess.run([Path(sys.argv[2]) / "actionc", "--mode", "mir6502", *flags,
                    "-o", path, row["source"]], check=True, stderr=subprocess.PIPE)
    return path.read_bytes()


def verify(im, edits, stem, data, text):
    expected = project(im, edits, im.origin)
    assert len(data) == len(expected)
    rotated = ""
    if data != expected:
        # Rotation can move code in a different loop when a page boundary changes.
        rotated = {
            "bench-cart": "SIEVE1028", "bench-standalone": "SIEVE1899",
            "full-cart": "SIEVE1028", "full-standalone": "SIEVE1899",
            "nongraphics-standalone": "BSORT",
        }[im.case]
        blocks = [b for b in im.blocks.values() if b["name"].startswith("M_BENCH_"+rotated+"_RUN_")]
        start, end = min(b["start"] for b in blocks), max(b["end"] for b in blocks)
        # BSORT also has a zero test immediately after the rotated inner
        # loop. Check the original load through the end of the outer update.
        for e in edits:
            if start <= e.start < end:
                assert rotated == "BSORT" and e.form == "zero"
                end = e.start - 2
        lo, hi = moved(start, edits)+6, moved(end, edits)+6
        assert data[:lo] == expected[:lo] and data[hi:] == expected[hi:]
    other = shifted(im) if rotated or im.case.startswith("music-") else None
    for delta in [512, 0]:
        origin = im.origin + delta
        listing = text.replace(f"ACTIONC_ORIGIN = ${im.origin:04X}", f"ACTIONC_ORIGIN = ${origin:04X}")
        assert not delta or listing != text
        xex, labels = link.assemble(stem, listing, "\n")
        assert (xex, labels) == link.assemble(stem, listing, "\r\n")
        if not rotated:
            assert xex == project(im, edits, origin), (im.case, delta)
        if delta and other:
            assert xex == other, im.case
        if not delta:
            assert xex == data
            if im.case.startswith("tn"):
                link.run_tn(stem, text, labels, im, "production", len(im.xex)-len(data))
    return rotated


keys = ("rewrite_analysis_builds byte_liveness_builds materializations parameter_home_trials "
        "cross_call_home_trials outline_trials loop_layout_trials branch_sharing_trials "
        "emission_invocations inner_emission_probes").split()
link.timings = []
results, cpu, counts = [], [], []
(work / "linked").mkdir(exist_ok=True)
for case in sorted(reference):
    im = Image(case)
    before, after = [work / mode / case for mode in ("base", "final-images")]
    assert before.with_suffix(".xex").read_bytes() == im.xex
    data = after.with_suffix(".xex").read_bytes()
    text = after.with_suffix(".asm").read_text()
    edits = selected(im)
    saved = len(im.xex) - len(data)
    assert saved == sum(e.saved for e in edits) and (saved or data == im.xex)
    assert relocated_map(im, edits, before.with_suffix(".map").read_text()) == after.with_suffix(".map").read_text(), case
    old = deferred(im.listing, len(im.code))
    assert {k: v-saved for k, v in old.items()} == deferred(text, len(data)-12), case
    rotated = verify(im, edits, work / "linked" / case, data, text)
    cpu.extend(check(im, "final-images", edits))
    for folder in (before, after):
        stats = json.loads((folder / "manifest.json").read_text())["work"]
        assert stats.get("branch_sharing_trials", 0) <= 1
        counts.append([case, folder.parent.name, *[stats.get(k, 0) for k in keys]])
    n = Counter(e.form for e in edits)
    assert stats.get("branch_carry_accepted", 0) == n["carry"]
    results.append([case, len(im.xex), len(data), saved, n["test"]+n["zero"], n["step"],
                    n["carry"], rotated, sha256(data).hexdigest()])
    print(case, saved, rotated, flush=True)

assert len(results) == 62
save("production.csv", "case base final saved comparisons indices carry rotation sha256", results)
save("work.csv", "case compiler " + " ".join(keys), counts)
save("cpu.csv", "case mode start form edge intervening_change cycles_delta pairs", cpu)
save("workloads.csv", "case mode arena panel64 peak_stack swap copy256 copy512", link.timings)
print("Bytes, comparisons, indices, carry", [sum(row[i] for row in results) for i in range(3, 7)])
print(sum(r[-1] for r in cpu), "paired executions")
