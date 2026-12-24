"""Run from the compiler root with two images.py directories and matching emitters."""
import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

BENCH = Path(__file__).resolve().parents[1]
COUNTS = ["materializations", "parameter_home_trials", "cross_call_home_trials",
          "sargs_trials", "emission_invocations", "inner_emission_probes"]


def rows(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def command(root, spec):
    args = [root / "actionc-emit", "--backend", "mir6502", "--profile", "modern",
            "--origin", spec["origin"], "--runtime", spec["runtime"], "--emit-load"]
    if spec["program"] == "robot":
        args += ["--module-path", "samples/mr-robot/practice"]
    return args + [spec["source"]]


def inspect(args, expected):
    with tempfile.TemporaryDirectory() as d:
        trace = Path(d) / "trace"
        data = subprocess.check_output([args[0], "--trace-mir6502", trace,
                                        "--trace-routine", "r0", "--trace-max-bytes",
                                        "134217728", *args[1:]])
        if data != expected:
            raise ValueError(f"Trace changed the output for {args}")
        work = json.loads((trace / "manifest.json").read_text())["work"]
        outcomes, forms, direct = [], [], []
        with (trace / "events.jsonl").open() as events:
            for event in map(json.loads, events):
                kind, item = event["kind"], event["data"]
                if kind == "sargs-link":
                    outcomes.append(item["outcome"])
                elif kind == "sargs-final":
                    forms.append(f"{item['name']}={item['form']}")
                elif kind == "sargs-direct":
                    direct.append(item.get("refused") or item["outcome"])
        return [" ".join(dict.fromkeys(outcomes)), " ".join(forms),
                " ".join(dict.fromkeys(direct)), *(work.get(k, 0) for k in COUNTS)]


def compare(before, after):
    cases = {s["program"] + "-" + s["runtime"]: s
             for s in rows(BENCH / "6502-byte-products/images.csv") if s["tree"] == "clean"}
    cases["robot-cart"] = dict(cases["robot-standalone"], runtime="cart")
    generic = {s["case"]: s for s in rows(BENCH / "6502-break/matrix.csv")
               if s["build"] == "generic"}
    if cases.keys() != generic.keys() or len(cases) != 28:
        raise ValueError("Unexpected input matrix")
    roots = {"before": before, "after": after}
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["case", "build", "source_sha256", "origin", "generic_bytes",
                     "xex_bytes", "xex_sha256", "outcome", "entries", "direct",
                     *COUNTS, "untraced_seconds"])
    for i, (name, spec) in enumerate(sorted(cases.items())):
        digest = hashlib.sha256(Path(spec["source"]).read_bytes()).hexdigest()
        if digest != generic[name]["source_sha256"]:
            raise ValueError(f"{name} source differs from the generic control")
        images, elapsed = {}, {}
        # Time both untraced compiles together, alternating the first compiler.
        for build in list(roots)[::1 if i % 2 == 0 else -1]:
            args = command(roots[build], spec)
            start = time.monotonic()
            data = subprocess.check_output(args)
            elapsed[build] = time.monotonic() - start
            if data != (roots[build] / "mir6502" / (name + ".xex")).read_bytes():
                raise ValueError(f"{name} {build} differs from images.py")
            images[build] = data
        for build, root in roots.items():
            data = images[build]
            detail = inspect(command(root, spec), data)
            writer.writerow([name, build, digest, spec["origin"], generic[name]["xex_bytes"],
                             len(data), hashlib.sha256(data).hexdigest(), *detail,
                             f"{elapsed[build]:.3f}"])
        sys.stdout.flush()


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("Pass the before and after directories")
    os.environ.pop("ACTIONC_MIR6502_PEEPHOLES", None)
    compare(*map(Path.resolve, map(Path, sys.argv[1:])))
