"""Compare polling, copy-only and selected MIR6502 images from the same sources."""
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
BUILDS = ("polling", "generic", "selected")


def rows(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def index(path):
    return {row["case"]: row for row in rows(path)}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inspect(compiler, args, expected):
    with tempfile.TemporaryDirectory() as d:
        trace = Path(d) / "trace"
        image = subprocess.check_output([
            compiler, "--trace-mir6502", trace, "--trace-routine", "r0",
            "--trace-max-bytes", "134217728", *args,
        ])
        if digest(image) != expected:
            raise ValueError("Detailed trace changed the image")
        outcomes, forms = [], []
        with (trace / "events.jsonl").open() as events:
            for event in map(json.loads, events):
                data = event["data"]
                if event["kind"] == "sargs-link":
                    outcomes.append(data["outcome"])
                if event["kind"] == "sargs-final":
                    forms.append(f"{data['name']}={data['form']}")
        return " ".join(dict.fromkeys(outcomes)), " ".join(forms)


def main():
    if len(sys.argv) != 7:
        sys.exit("Pass three matrix directories, then three matching actionc-emit binaries")
    roots = dict(zip(BUILDS, map(Path, sys.argv[1:4])))
    compilers = dict(zip(BUILDS, map(Path.resolve, map(Path, sys.argv[4:]))))
    work = {b: index(root / "work.csv") for b, root in roots.items()}
    files = {b: index(root / "images.csv") for b, root in roots.items()}
    cases = {r["program"] + "-" + r["runtime"]: r
             for r in rows(HERE.parent / "6502-byte-products/images.csv") if r["tree"] == "clean"}
    cases["robot-cart"] = dict(cases["robot-standalone"], runtime="cart")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    counts = ["materializations", "parameter_home_trials", "cross_call_home_trials",
              "sargs_trials", "emission_invocations", "inner_emission_probes"]
    writer.writerow(["case", "build", "source_sha256", "xex_bytes", "xex_sha256",
                     "classic_bytes", "classic_sha256", "descriptors", "outcomes", "entries",
                     *counts, "untraced_seconds"])
    for i, (case, spec) in enumerate(sorted(cases.items())):
        args = ["--backend", "mir6502", "--profile", "modern", "--origin", spec["origin"],
                "--runtime", spec["runtime"], "--emit-load"]
        if spec["program"] == "robot":
            args.extend(["--module-path", "samples/mr-robot/practice"])
        args.append(spec["source"])
        source = digest(Path(spec["source"]).read_bytes())
        elapsed = {}
        # Rotate the first compiler. Each build has its own output hash.
        start = i % len(BUILDS)
        for b in BUILDS[start:] + BUILDS[:start]:
            before = time.monotonic()
            image = subprocess.check_output([compilers[b], *args])
            elapsed[b] = time.monotonic() - before
            w, f = work[b][case], files[b][case]
            if (source != w["source_sha256"] or digest(image) != w["xex_sha256"]
                    or digest(image) != f["mir_sha256"] or len(image) != int(w["xex_bytes"])):
                raise ValueError(f"{case} {b} differs from its matrix")
        if int(work["selected"][case]["xex_bytes"]) > int(work["generic"][case]["xex_bytes"]):
            raise ValueError(f"{case} grew against generic")
        outcomes, entries = inspect(compilers["selected"], args, work["selected"][case]["xex_sha256"])
        for b in BUILDS:
            w, f = work[b][case], files[b][case]
            listing = (roots[b] / "mir6502" / (case + ".asm")).read_text()
            descriptors = listing.count("; SArgs descriptor")
            if b == "selected" and descriptors != entries.count("=generic"):
                raise ValueError(f"Incomplete final trace for {case}")
            writer.writerow([case, b, source, w["xex_bytes"], w["xex_sha256"],
                             f["optimized_bytes"], f["optimized_sha256"], descriptors,
                             outcomes if b == "selected" else "", entries if b == "selected" else "",
                             *(w[k] for k in counts), f"{elapsed[b]:.3f}"])
        sys.stdout.flush()


if __name__ == "__main__":
    main()
