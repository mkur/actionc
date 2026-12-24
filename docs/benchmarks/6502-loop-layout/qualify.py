"""Build or compare paired release artifacts for the 30-case loop layout matrix."""
import argparse
import csv
from hashlib import sha256
import json
from pathlib import Path
import subprocess


CASES = Path(__file__).resolve().parent.parent / "6502-constant-scaling" / "images.csv"


def build(directory, row):
    key = row["case"]
    name, runtime = key.rsplit("-", 1)
    target = directory / "mir6502" / key
    target.parent.mkdir(exist_ok=True)
    args = ["--runtime", runtime, "--origin", row["origin"]]
    if name == "robot":
        args += ["--module-path", "samples/mr-robot/practice"]
    subprocess.run([directory / "bin/actionc", "--mode", "mir6502", *args,
                    "--listing", target.with_suffix(".asm"), "-o", target.with_suffix(".xex"),
                    row["source"]], check=True)
    # Keep snapshots small. Selection events and work counters cover the whole program.
    filters = {"bench": ["r30", "r31", "r32"], "robot": ["r40"], "tn": ["SwapWin"]}
    selectors = [arg for rid in filters.get(name, ["r0"]) for arg in ("--trace-routine", rid)]
    subprocess.run([directory / "bin/actionc-emit", "--profile", "modern", "--backend", "mir6502",
                    *args, "--emit-listing", "--trace-mir6502", directory / key,
                    *selectors, row["source"]], check=True, stdout=subprocess.DEVNULL)


def read(directory, key):
    image = (directory / "mir6502" / f"{key}.xex").read_bytes()
    trace = directory / key
    manifest = json.loads((trace / "manifest.json").read_text())
    assert manifest["status"] == "complete", trace
    with (trace / "events.jsonl").open() as stream:
        events = [json.loads(line) for line in stream if '"loop-layout-' in line]
    return image, manifest["work"], events


def compare(control, optimized, row):
    key = row["case"]
    before, a, _ = read(control, key)
    after, b, events = read(optimized, key)
    sites = [e["data"] for e in events if e["kind"] == "loop-layout-price"]
    refusals = [e["data"]["reason"] for e in events if e["kind"] == "loop-layout-refusal"]
    groups = [e["data"] for e in events if e["kind"] == "loop-layout-group"]
    trials = b.get("loop_layout_trials", 0)
    assert len(before) == len(after), key
    assert b["emission_invocations"] - a["emission_invocations"] == trials == len(groups) <= 1, key
    for counter in ("materializations", "parameter_home_trials", "cross_call_home_trials",
                    "widened_byte_product_trials", "widened_byte_product_resumes"):
        assert a.get(counter) == b.get(counter), (key, counter)
    group = groups[0] if groups else {}
    selected = group["sites"] if group.get("outcome") == "accepted" else []
    assert bool(selected) == (before != after), key
    return {
        "case": key, "origin": row["origin"],
        "control_bytes": len(before), "optimized_bytes": len(after),
        "control_sha256": sha256(before).hexdigest(), "optimized_sha256": sha256(after).hexdigest(),
        "candidates": len(sites) + len(refusals) - refusals.count("conflict"),
        "profitable": len(sites), "unknown_profitable": sum(s["trips"] is None for s in sites),
        "trials": trials, "selected": len(selected),
        "unknown_selected": sum(s["trips"] is None for s in selected),
        "refusals": " ".join(refusals), "rollback": group.get("reason"),
        "emissions_before": a["emission_invocations"], "emissions_after": b["emission_invocations"],
        "probes_before": a["inner_emission_probes"], "probes_after": b["inner_emission_probes"],
    }


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", type=Path)
    parser.add_argument("optimized", type=Path)
    parser.add_argument("--build", action="store_true", help="use bin/actionc and bin/actionc-emit in each directory")
    args = parser.parse_args()
    with CASES.open(newline="") as stream:
        cases = list(csv.DictReader(stream))
    if args.build:
        for case in cases:
            for directory in (args.control, args.optimized):
                build(directory, case)
    rows = [compare(args.control, args.optimized, case) for case in cases]
    with (args.optimized / "images.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
