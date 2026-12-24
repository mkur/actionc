"""Measure selected entry consumers and keep the SORT VM input format."""
import csv
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile

BENCH = Path(__file__).resolve().parents[1]
# Use the same CLI controls, MADS round trips and label export as the dispatcher study.
measure = runpy.run_path(str(BENCH / "6502-branching-tail-calls/measure.py"))["measure"]
COMPARISONS = [kind + order for kind in "BCIS" for order in ["Ascend", "Descend"]]
CASES = [
    ("Neutral", "fixtures/runtime/direct_parameter_bytes.act",
     ["Earlier", "Lower", "Sequential", "Matching"], None),
    ("Sort", "samples/toolkit/modern/SORT.DM1", COMPARISONS, "PROC_SORTB"),
    ("Sort2", "samples/toolkit/modern/SORT.DM2", COMPARISONS, "PROC_SORTS"),
]


def inspect(tools, out, case, source, names, symbol, runtime):
    key = f"{case}-{runtime}"
    prefix = out / key
    with tempfile.TemporaryDirectory() as work:
        trace = Path(work) / "trace"
        filters = [item for name in names for item in ("--trace-routine", name)]
        data = subprocess.check_output([
            tools / "actionc-emit", "--trace-mir6502", trace, "--trace-max-bytes", "134217728",
            *filters, "--profile", "modern", "--backend", "mir6502", "--runtime", runtime,
            "--origin", "0x3000", "--emit-load", source])
        if data != prefix.with_suffix(".xex").read_bytes():
            raise ValueError(f"{key} changed with trace filters")
        final = json.loads((trace / "manifest.json").read_text())["final_snapshot"]
        mir = (trace / f"snapshot-{final:06d}.mir").read_text()
        prefix.with_suffix(".mir").write_text(mir)
        with (trace / "events.jsonl").open() as events, prefix.with_suffix(".jsonl").open("w") as log:
            for line in events:
                if json.loads(line)["kind"].startswith("direct-parameter"):
                    log.write(line)
    listing = prefix.with_suffix(".asm").read_text()
    for name in names:
        lo, hi = re.search(rf"^; ===== PROC {name} \$(\w+)\.\.\$(\w+)", listing, re.M).groups()
        body = mir.split(f" {name}\n")[1].split("\nroutine ")[0]
        homes = re.findall(r"^  param .+ -> (.+)$", body, re.M)
        stores = re.findall(r"^  store\.b param (.+)$", body, re.M)
        uses = [line.split(" + ", 1)[1] for line in body.splitlines()
                if line.startswith("  materialize_indexed ")]
        yield [key, final, name, int(hi, 16) - int(lo, 16), *homes, " | ".join(stores), *uses]


if __name__ == "__main__":
    tools, out = map(Path, sys.argv[1:])
    os.environ.pop("ACTIONC_MIR6502_PEEPHOLES", None)
    out.mkdir()
    with (out / "images.csv").open("w", newline="") as images, (out / "sites.csv").open("w", newline="") as sites:
        sizes, bodies = [csv.writer(f, lineterminator="\n") for f in (images, sites)]
        sizes.writerow("case source_sha256 bytes sha256 materializations home_trials cross_trials emissions probes".split())
        bodies.writerow("case snapshot routine bytes home1 home2 captures first second".split())
        for spec in CASES:
            case, source, names, symbol = spec
            for rt in ("cart", "standalone"):
                controls = ["Compare", "Swap"] if symbol else names[:2]
                row = measure(tools, out, case, source, controls, symbol, rt)
                sizes.writerow(row[:4] + row[-6:-1])
                bodies.writerows(inspect(tools, out, *spec, rt))
