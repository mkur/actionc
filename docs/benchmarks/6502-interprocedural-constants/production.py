"""Compare two release builds from the repository root and export SORT VM inputs."""
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
COUNTERS = ("materializations", "parameter_home_trials", "cross_call_home_trials",
            "emission_invocations", "inner_emission_probes")
ENTRIES = {"sort-dm1": ("Sort", "PROC_SORTB"), "sort-dm2": ("Sort2", "PROC_SORTS")}


def cases():
    with (HERE.parent / "6502-byte-products/images.csv").open(newline="") as stream:
        for spec in csv.DictReader(stream):
            if spec["tree"] == "clean" and spec["runtime"] == "standalone":
                for runtime in ("cart", "standalone"):
                    yield dict(spec, runtime=runtime)


def options(spec):
    args = ["--runtime", spec["runtime"], "--origin", spec["origin"]]
    if spec["program"] == "robot":
        args += ["--module-path", "samples/mr-robot/practice"]
    return args


def emit(tools, spec, *extra):
    return subprocess.check_output([tools / "actionc-emit", "--profile", "modern",
                                    "--backend", "mir6502", *options(spec), *extra,
                                    "--emit-load", spec["source"]])


def measure(tools, spec, out, temp):
    asm, obj = temp / "input.asm", temp / "input.xex"
    subprocess.run([tools / "actionc", "--mode", "mir6502", *options(spec),
                    "--listing", asm, "-o", obj, spec["source"]], check=True)
    data = obj.read_bytes()
    text = asm.read_text()
    nir = subprocess.check_output([tools / "actionc-emit", "--profile", "modern",
                                   "--backend", "mir6502", *options(spec),
                                   "--emit-optimized-nir", spec["source"]], text=True)
    entry_id = re.search(r"^routine (r[0-9]+) .* entry=program", nir, re.M)[1]
    trace = temp / "trace"
    traced = emit(tools, spec, "--trace-mir6502", trace, "--trace-routine", entry_id)
    if traced != data:
        raise ValueError(f"{spec['program']} trace mismatch")
    manifest = json.loads((trace / "manifest.json").read_text())
    if manifest["filter_errors"]:
        raise ValueError(manifest["filter_errors"])
    for ext, ending in (("lf", "\n"), ("crlf", "\r\n")):
        trial = temp / f"{ext}.asm"
        trial.write_bytes(text.replace("\n", ending).encode())
        lab, xex = trial.with_suffix(".lab"), trial.with_suffix(".xex")
        subprocess.run([os.environ.get("ACTIONC_MADS", "mads"), trial,
                        "-t:" + str(lab), "-o:" + str(xex), "-s"], check=True)
        if xex.read_bytes() != data:
            raise ValueError(f"{spec['program']} {ext} MADS mismatch")
    if spec["program"] in ENTRIES:
        name, symbol = ENTRIES[spec["program"]]
        key = out / (name + "-" + spec["runtime"])
        entry, = [int(line.split()[1], 16) for line in lab.read_text().splitlines()
                  if line.split()[-1:] == [symbol]]
        key.with_suffix(".entry").write_text(str(entry))
        key.with_suffix(".xex").write_bytes(data)
    return [len(data), hashlib.sha256(data).hexdigest(),
            *(manifest["work"].get(k, 0) for k in COUNTERS)]


def compare(builds, out):
    with (out / "production.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["case", "source", "origin", "source_sha256",
                         *(f"{stage}_{k}" for stage in builds for k in ("bytes", "sha256", *COUNTERS))])
        for spec in cases():
            case = spec["program"] + "-" + spec["runtime"]
            print(case, flush=True)
            row = [case, spec["source"], spec["origin"],
                   hashlib.sha256(Path(spec["source"]).read_bytes()).hexdigest()]
            for stage, tools in builds.items():
                with tempfile.TemporaryDirectory() as temp:
                    row.extend(measure(tools, spec, out / stage, Path(temp)))
            writer.writerow(row)
            stream.flush()


def verify(out):
    def read(path):
        with path.open(newline="") as stream:
            return list(csv.DictReader(stream))

    baseline = {r["case"]: r["xex_sha256"] for r in
                read(HERE.parent / "6502-caller-aware-captures/matrix.csv")}
    controls = {(r["trial"], r["case"]): r for r in read(HERE / "images.csv")}
    rows = read(out / "production.csv")
    if len(rows) != len(baseline) or {r["case"] for r in rows} != baseline.keys():
        raise ValueError("incomplete matrix")
    for row in rows:
        case = row["case"]
        if row["base_sha256"] != baseline[case]:
            raise ValueError(f"{case} baseline mismatch")
        if not case.startswith("sort-dm1-"):
            for key in ("sha256", *COUNTERS):
                if row["base_" + key] != row["final_" + key]:
                    raise ValueError(f"{case} changed {key}")
    for stage in ("base", "final"):
        log = (out / stage / "vm.log").read_text()
        clocks = {(name, order): cycles for name, order, cycles in
                  re.findall(r"(Sort2?-(?:cart|standalone)) ([01]) (\d+)", log)}
        for row in rows:
            program, runtime = row["case"].rsplit("-", 1)
            if program not in ENTRIES:
                continue
            name = ENTRIES[program][0] + "-" + runtime
            trial = "prune" if stage == "final" and program == "sort-dm1" else "base"
            control = controls[trial, name]
            if (row[stage + "_sha256"] != control["sha256"]
                    or clocks[name, "0"] != control["ascending"]
                    or clocks.get((name, "1"), "") != control["descending"]):
                raise ValueError(f"{stage} {name} differs from {trial}")
            print(stage, name, control["total_cycles"])


def timings(builds, out):
    with (out / "timings.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["program", "round", "first", "base_seconds", "final_seconds"])
        for spec in cases():
            if spec["program"] not in ("tn", "robot") or spec["runtime"] != "standalone":
                continue
            reference = emit(builds["base"], spec)
            for i in range(6):
                order = list(builds)[::1 if i % 2 == 0 else -1]
                seconds = {}
                for stage in order:
                    start = time.perf_counter()
                    data = emit(builds[stage], spec)
                    seconds[stage] = round(time.perf_counter() - start, 4)
                    if data != reference:
                        raise ValueError(spec["program"])
                writer.writerow([spec["program"], i + 1, order[0], seconds["base"], seconds["final"]])
                stream.flush()


if __name__ == "__main__":
    if sys.argv[1] == "verify":
        verify(Path(sys.argv[2]))
        sys.exit(0)
    mode, base, final, output = sys.argv[1:]
    os.environ.pop("ACTIONC_MIR6502_PEEPHOLES", None)
    root = Path(output)
    builds = {"base": Path(base), "final": Path(final)}
    for stage in builds:
        (root / stage).mkdir(parents=True, exist_ok=True)
    {"compare": compare, "timings": timings}[mode](builds, root)
