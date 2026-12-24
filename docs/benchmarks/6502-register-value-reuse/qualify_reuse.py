"""Compare release controls, individual register reuse rules and combined output."""
import argparse
import csv
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import shutil
import sys

audit = Path(__file__).resolve().parents[1] / "6502-loop-layout"
sys.path.insert(0, str(audit))
import qualify
import linked


def write(path, rows):
    with path.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def decision(events):
    return [(s["routine"], s["header"]) for e in events
            if e["kind"] == "loop-layout-group" and e["data"]["outcome"] == "accepted"
            for s in e["data"]["sites"]]


def measurements(directory, key):
    with (directory / key / "events.jsonl").open() as stream:
        return sum('"purpose":"late-cleanup-cost-and-layout"' in line and '"kind":"attempt-start"' in line
                   for line in stream)


def compare(root, case):
    key = case["case"]
    before, a, old_layout = qualify.read(root / "base", key)
    after, b, new_layout = qualify.read(root / "final", key)
    assert len(after) <= len(before), key
    for counter in ("materializations", "parameter_home_trials", "cross_call_home_trials",
                    "widened_byte_product_trials", "widened_byte_product_resumes", "loop_layout_trials"):
        assert a.get(counter) == b.get(counter), (key, counter)
    with (root / "final" / key / "events.jsonl").open() as stream:
        events = [json.loads(line) for line in stream if '"kind":"register-reuse-' in line]
    selected = [e["data"]["sites"] for e in events if e["kind"] == "register-reuse-selection"]
    assert len(selected) <= 1
    sites = selected[0] if selected else []
    proposed = [e["data"] for e in events if e["kind"] == "register-reuse-applied"
                and e["data"]["stage"] == "physical-deletion"]
    candidates = {(s["routine"], s["rule"], tuple(s["producer"]), tuple(s["consumer"]))
                  for row in proposed for s in row["sites"]}
    if before != after:
        assert sites, key
    old = measurements(root / "base", key)
    new = measurements(root / "final", key)
    assert new - old == b["emission_invocations"] - a["emission_invocations"], key
    return dict(case=key, origin=case["origin"], control_bytes=len(before), optimized_bytes=len(after),
                control_sha256=sha256(before).hexdigest(), optimized_sha256=sha256(after).hexdigest(),
                proposed_sites=len(candidates), trials=len(proposed), selected=len(sites),
                rules=" ".join(sorted(s["rule"] for s in sites)),
                layout_changed=int(decision(old_layout) != decision(new_layout)),
                cleanup_before=old, cleanup_after=new,
                emissions_before=a["emission_invocations"], emissions_after=b["emission_invocations"],
                probes_before=a["inner_emission_probes"], probes_after=b["inner_emission_probes"])


def check_listing(root, directory, origin, runtime, compiler=None):
    """Reassemble each listing. Check page-preserving relocation for both CLI builds."""
    image = directory / "mir6502" / f"bench-{runtime}.xex"
    text = image.with_suffix(".asm").read_text()
    scratch = root / "relocation"
    scratch.mkdir(exist_ok=True)
    for address in ((origin, origin + 0x200) if compiler else (origin,)):
        asm = scratch / "check.asm"
        obj = asm.with_suffix(".xex")
        asm.write_text(text.replace(f"ACTIONC_ORIGIN = ${origin:04X}",
                                    f"ACTIONC_ORIGIN = ${address:04X}"))
        subprocess.run(["mads", "-s", "-o:" + str(obj), asm], check=True)
        reference = image
        if origin != address:
            reference = scratch / "fresh.xex"
            subprocess.run([root / compiler / "bin/actionc", "--mode", "mir6502",
                            "--runtime", runtime, "--origin", hex(address),
                            "-o", reference, "samples/benchmarks/suite-compat.act"], check=True)
        assert reference.read_bytes() == obj.read_bytes(), (directory, runtime, address)


def measure(root, runner):
    rows = []
    for origin in ("2000", "20f2"):
        for mode in ("control", "a", "zero", "y", "zero-y", "all"):
            directory = root / "modes" / origin / mode
            compiler = {"control": "base", "all": "final"}.get(mode)
            for runtime in ("standalone", "cart"):
                if compiler:
                    target = (root if origin == "2000" else root / "second") / compiler
                    image = Path("mir6502", f"bench-{runtime}.xex")
                    assert (directory / image).read_bytes() == (target / image).read_bytes(), directory
                check_listing(root, directory, int(origin, 16), runtime, compiler)
            linked.measure(directory, runner)
            subprocess.run([sys.executable, audit / "check_cycles.py", directory], check=True)
            with (directory / "results.csv").open() as stream:
                rows.extend(dict(origin="0x" + origin.upper(), mode=mode, **r) for r in csv.DictReader(stream))
    assert len(rows) == 72
    for runtime in ("standalone", "cart"):
        for kernel in ("BSORT", "SIEVE1028", "SIEVE1899"):
            times = {row["mode"]: int(row["local_model"]) for row in rows
                     if row["build"] == runtime and row["kernel"] == kernel and row["origin"] == "0x2000"}
            assert times["all"] < times["control"], (runtime, kernel, times)
    write(root / "linked.csv", rows)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--build", choices=["base", "final"])
    parser.add_argument("--measure", type=Path)
    args = parser.parse_args()
    with qualify.CASES.open() as stream:
        cases = list(csv.DictReader(stream))
    if args.build:
        second = args.root / "second" / args.build
        if not (second / "bin").exists():
            shutil.copytree(args.root / args.build / "bin", second / "bin")
        for case in cases:
            qualify.build(args.root / args.build, case)
            if case["case"].startswith("bench-"):
                qualify.build(args.root / "second" / args.build, dict(case, origin="0x20F2"))
    elif args.measure:
        measure(args.root, args.measure)
    else:
        write(args.root / "images.csv", [compare(args.root, case) for case in cases])
