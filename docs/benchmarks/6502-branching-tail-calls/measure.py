"""Measure selected snapshots, verify listings, and export the VM controls."""
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def measure(tools, out, case, source, names, symbol, runtime):
    key = f"{case}-{runtime}"
    asm, xex = out / (key + ".asm"), out / (key + ".xex")
    opts = ["--origin", "0x3000", "--runtime", runtime]
    subprocess.run([tools / "actionc", "--mode", "mir6502", *opts, "--listing", asm,
                    "-o", xex, source], check=True)
    data = xex.read_bytes()
    with tempfile.TemporaryDirectory() as temp:
        trace = Path(temp) / "trace"
        filters = [item for name in names for item in ("--trace-routine", name)]
        linked = subprocess.check_output([tools / "actionc-emit", "--trace-mir6502", trace,
                                          *filters, "--profile", "modern", "--backend",
                                          "mir6502", *opts, "--emit-load", source])
        if linked != data:
            raise ValueError(f"{key} trace mismatch")
        manifest = json.loads((trace / "manifest.json").read_text())
        final = manifest["final_snapshot"]
        mir = (trace / f"snapshot-{final:06d}.mir").read_text()
        text = asm.read_text()
        for ending in ("\n", "\r\n"):
            trial = Path(temp) / "trial.asm"
            trial.write_bytes(text.replace("\n", ending).encode())
            lab, obj = trial.with_suffix(".lab"), trial.with_suffix(".xex")
            subprocess.run([os.environ.get("ACTIONC_MADS", "mads"), trial, "-t:" + str(lab),
                            "-o:" + str(obj), "-s"], check=True)
            if obj.read_bytes() != data:
                raise ValueError(f"{key} MADS mismatch")
        with (trace / "events.jsonl").open() as events:
            captures = sorted({(d["owner"], d["byte"], d["outcome"], d["private"], d["unexposed"])
                               for event in map(json.loads, events) if event["kind"] == "tail-captures"
                               for d in [event["data"]]})
        if symbol:
            xex.with_suffix(".lab").write_bytes(lab.read_bytes())
            entry, = [int(line.split()[1], 16) for line in lab.read_text().splitlines()
                      if line.split()[-1:] == [symbol]]
            xex.with_suffix(".entry").write_text(str(entry))
    observations = " ".join(f"r{owner}/${byte:02X}/{reason}/{int(private)}/{int(hidden)}"
                            for owner, byte, reason, private, hidden in captures)
    fields = []
    for name in names:
        lo, hi = re.search(rf"^; ===== PROC {name} \$(\w+)\.\.\$(\w+)", text, re.M).groups()
        body = mir.split(f" {name}\n")[1].split("\nroutine ")[0]
        fields += [name, int(hi, 16) - int(lo, 16), body.count("  call r"),
                   len(re.findall(r"^  [xy] =\.b load ", body, re.M)),
                   len(re.findall(r"^  store\.b param .+, [xy]$", body, re.M))]
    work = manifest["work"]
    return [key, hashlib.sha256(Path(source).read_bytes()).hexdigest(), len(data),
            hashlib.sha256(data).hexdigest(), final, *fields, *[work.get(k, 0) for k in
            ("materializations", "parameter_home_trials", "cross_call_home_trials",
             "emission_invocations", "inner_emission_probes")], observations]


if __name__ == "__main__":
    tools, out = map(Path, sys.argv[1:])
    out.mkdir()
    os.environ.pop("ACTIONC_MIR6502_PEEPHOLES", None)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow("case source_sha256 bytes sha256 snapshot first size1 calls1 reloads1 captures1 "
                    "second size2 calls2 reloads2 captures2 materializations home_trials cross_trials "
                    "emissions probes capture_attempts".split())
    for spec in [("Neutral", "fixtures/runtime/branching_tail_calls.act", ["Evaluate", "Arrange"], None),
                 ("Sort", "samples/toolkit/modern/SORT.DM1", ["Compare", "Swap"], "PROC_SORTB"),
                 ("Sort2", "samples/toolkit/modern/SORT.DM2", ["Compare", "Swap"], "PROC_SORTS")]:
        for rt in ("cart", "standalone"):
            writer.writerow(measure(tools, out, *spec, rt))
