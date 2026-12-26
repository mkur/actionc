"""Reconcile production output with the local audit and independently reassemble every win."""
from hashlib import sha256
import csv
import json
from pathlib import Path
import sys
import subprocess
import shutil

audit = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(audit))
import link
from sites import Image, reference, save, work

def counts(folder, name):
    return json.loads((work / folder / name / "manifest.json").read_text())["work"]


def pair(name):
    before, after = [counts(folder, name) for folder in ("base", "final-images")]
    keys = "materializations parameter_home_trials cross_call_home_trials outline_trials loop_layout_trials".split()
    fixed = [before.get(k, 0) for k in keys]
    assert fixed == [after.get(k, 0) for k in keys], name
    attempts = after.get("branch_sharing_trials", 0)
    assert attempts <= 1
    assert after["emission_invocations"] == before["emission_invocations"] + attempts
    return [*fixed, before["emission_invocations"], after["emission_invocations"],
            before["inner_emission_probes"], after["inner_emission_probes"], attempts,
            *[after.get("branch_sharing_" + form, 0) for form in ("single", "first", "second", "pinned")]]


def assemble(im, group, text, data, exact):
    stem = work / "linked" / im.case
    stem.parent.mkdir(exist_ok=True)
    for delta in (0x200, 0):
        origin = im.origin + delta
        listing = text.replace(f"ACTIONC_ORIGIN = ${im.origin:04X}", f"ACTIONC_ORIGIN = ${origin:04X}")
        assert delta == 0 or listing != text
        expected = link.relocated(im, group, origin)
        if not exact:
            # A Sieve loop rotation changes with the branch page cost.
            # Compare the rest against the audit, then compile at the other origin.
            changed = [i-6 for i, (x, y) in enumerate(zip(data, link.relocated(im, group, im.origin))) if x != y]
            kernel = {"bench-cart": "SIEVE1028", "bench-standalone": "SIEVE1899"}[im.case]
            routine = [b for b in im.blocks.values() if b["name"].startswith(f"M_BENCH_{kernel}_RUN_")]
            cuts = {s.jump.pc for s, _ in group.values()}
            low = link.moved(min(b["start"] for b in routine), cuts)
            high = link.moved(max(b["end"] for b in routine), cuts)
            assert changed and all(low <= i < high for i in changed), (im.case, changed)
            expected = data
            if delta:
                target = work / (im.case+"-shifted.xex")
                subprocess.run([Path(sys.argv[2]) / "actionc", "--mode", "mir6502", "--runtime",
                                im.case.rsplit("-", 1)[1], "--origin", hex(origin), "-Os", "-o",
                                target, "samples/benchmarks/suite-compat.act"], check=True)
                expected = target.read_bytes()
        image, labels = link.assemble(stem, listing, "\n")
        assert image == expected and (delta or image == data), im.case
        assert (image, labels) == link.assemble(stem, listing, "\r\n")
    if im.case.startswith("tn"):
        link.run_tn(stem, text, labels, im, "production", 3*len(group))


audit_rows = {r["case"]: r for r in csv.DictReader((audit / "trials.csv").open()) if r["mode"] == "local"}
rows = []
local = []
(work / 'local').mkdir(exist_ok=True)
link.timings = []
for name in sorted(reference):
    im = Image(name)
    group = im.select("local")
    final = work / "final-images" / name
    data = final.with_suffix(".xex").read_bytes()
    digest = sha256(data).hexdigest()
    stats = pair(name)
    assert reference[name] == sha256((work / "base" / (name+".xex")).read_bytes()).hexdigest()
    assert len(data) + 3*len(group) == len(im.xex), name
    assert sum(stats[-4:-1]) == len(group)
    if group:
        exact = digest == audit_rows[name]["sha256"]
        assert exact or name in ("bench-cart", "bench-standalone"), name
        local.append([name, "local", "local"])
        shutil.copyfile(final.with_suffix(".xex"), work / "local" / (name+".xex"))
        text = final.with_suffix(".asm").read_text().replace("\r\n", "\n")
        assemble(im, group, text, data, exact)
    else:
        assert data == im.xex
    rows.append([name, len(im.xex), len(data), len(im.xex)-len(data), *stats, digest])

save("production.csv", "case base final saved materializations home_trials cross_call_trials outline_trials loop_trials "
     "base_emissions final_emissions base_probes final_probes trials single first second pinned sha256", rows)
save("workloads.csv", "case mode arena panel64 peak_stack swap copy256 copy512", link.timings)
print(len(rows), "images,", sum(bool(row[3]) for row in rows), "changed,", sum(row[3] for row in rows), "bytes")
# Run the audit CPU checker on the actual production images.
save("trials.csv", "case mode artifact", local)
subprocess.run([sys.executable, audit / "check.py", work], check=True)
