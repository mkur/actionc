"""Measure standalone size inlining decisions with the current release binaries."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import subprocess as sp
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
BENCH = HERE.parent
ROOT = BENCH.parents[1]
WORK = ROOT / "build/early-inline"


def read(path):
    with path.open(newline="") as file:
        return list(csv.DictReader(file))


def write(path, rows):
    with path.open("w", newline="") as file:
        out = csv.DictWriter(file, rows[0], lineterminator="\n")
        out.writeheader()
        out.writerows(rows)


def callbacks():
    # Keep these substitutions paired with option_result_cost.rs.
    source = ROOT / "fixtures/runtime/option-result"
    for name, calls in {
        "filter": ["Direct(item)", "Indirect(item,@Keep,@Points)", "Wrapped(item)"],
        "steps": ["Nested(seed)", "Checked(seed)", "Indirect(seed,@Second)", "Wrapped(seed)"],
        "translate": ["Direct(item)", "Indirect(item,@Convert)", "Wrapped(item)"],
    }.items():
        text = (source / (name + ".act")).read_text()
        line, = [s for s in text.splitlines() if s.startswith("  LET answer=")]
        yield name, text
        for call in calls:
            yield name + "-" + call.split("(")[0], text.replace(line, "  LET answer=" + call)
    wide = (source / "reuse.act").read_text()
    two = wide.replace("@Wider", "@Increment").replace("O.Option<CARD>", "O.Option<BYTE>")
    yield "one", two.replace("@Other", "@Increment")
    yield "two", two
    yield "reuse", wide


def probes():
    # Vary only the leaf, keeping the caller and the two layout alternatives.
    drivers = dict(callbacks())
    for driver, original in [("filter", "n<10"), ("one", "n+1")]:
        for label, expr in [
            ("identity", "n"), ("decrement", "n-1"), ("double", "n+n"),
            ("mask", "n AND 15"), ("xor", "n XOR 3"), ("add-zero", "n+0"),
            ("equal", "n=7"), ("below-one", "n<1"), ("nonzero", "n#0"),
            ("either", "n=3 OR n=9"), ("both", "n=9 AND n<10"),
            ("sign", "n<128"), ("positive", "n>=1"), ("max", "n<255"),
            ("above-one", "n>1"), ("zero", "n=0"),
        ]:
            text = drivers[driver]
            assert f"RETURN({original})" in text
            yield f"{driver}-{label}", text.replace(f"RETURN({original})", f"RETURN({expr})", 1)


def inputs(suite):
    sources = WORK / "sources"
    sources.mkdir(exist_ok=True, parents=True)
    small = BENCH / "6502-inlining-cost"
    if suite == "probes":
        apps = set()
        cases = [(name, text, "0x3000") for name, text in probes()]
    elif suite == "holdout":
        apps = {"kalscope-standalone", "bench-standalone"}
        cases = [(f"hold-{r['func']}-{r['caller']}", r["source"], r["origin"])
                 for r in read(small / "holdout.csv") if r["runtime"] == "standalone"]
    else:
        apps = {"robot-full", "robot-standalone", "tn-standalone"}
        cases = [(name, text, "0x3000") for name, text in callbacks()]
        cases += [("small-" + r["case"], r["source"], "0x3000") for r in read(small / "cases.csv")]
    for name, source, origin in cases:
        path = sources / (name + ".act")
        path.write_bytes(source.encode())
        yield name, ["--origin", origin, str(path)]
    for row in read(BENCH / "6502-standalone-release/cases.csv"):
        if row["case"] not in apps:
            continue
        paths = row["module_paths"].split()
        if row["case"] == "robot-full" and not all((ROOT / p).is_dir() for p in paths):
            print("Full Mr. Robot inputs missing")
            continue
        flags = [x for path in paths for x in ("--module-path", path)]
        yield row["case"], ["--origin", row["origin"], *flags, row["source"]]


def groups(folder, name, manifest):
    # A decision closes one group. Repeated aggregate layouts have separate
    # inlining attempts even when all routine and block IDs coincide.
    rows = []
    attempts = {}
    layout = "single"
    active = None
    cores = 0
    end = None
    with (folder / "events.jsonl").open() as events:
        for line in events:
            if '"kind":"snapshot"' in line or '"kind":"rewrite-' in line:
                continue
            e = json.loads(line)
            a, kind, v = e["attempt"], e["kind"], e["data"]
            if e["id"] == manifest["final_layout"]:
                end = v["occupied_end"]
            if kind == "attempt-start":
                if v["stage"] == "inlining":
                    attempts[a] = (layout, len(attempts), 0)
                if v["stage"] == "core-materialization":
                    cores += 1
                continue
            if kind in ("work-begin", "work-end"):
                key = v["name"]
                if key.startswith("aggregate_"):
                    layout = key.split("_")[1] if kind == "work-begin" else "single"
                if key == "inline_candidate_materializations":
                    if kind == "work-begin":
                        start = cores
                    else:
                        active["cores"] = cores - start
                continue
            if a not in attempts:
                continue
            if kind == "inline-planning-estimate":
                assert active is None
                sites = v["arguments"]
                assert len(sites) == v["sites"]
                active = dict(caller=v["caller"], callee=v["callee"], sites=v["sites"],
                              inputs="/".join(s["input"] for s in sites),
                              args="/".join("+".join(s["widths"]) for s in sites),
                              results="/".join((s["result"] or "-") + ("+" if s["additional"] else "")
                                               for s in sites),
                              last=any(s["last"] for s in sites),
                              planned=v["form"], predicted=v["growth"], candidate=v["size_candidate"])
            elif kind == "inline-growth-estimate":
                active["linked"] = v["estimated_growth_bytes"]
            elif kind == "inline-expansion":
                active.update(form=v["form"], omitted=sum(not r["write"] for r in v["routes"] or []))
            elif kind == "inline-layout":
                active["bytes"] = v["image_delta"]
                if v["after_end"] is not None and v["before_end"] is not None:
                    active["extent"] = v["after_end"] - v["before_end"]
            elif kind == "goal-comparison" and v["selector"] == "inline":
                active["timing"] = v["timing"]
            elif kind == "inline-selection":
                side, attempt, group = attempts[a]
                attempts[a] = (side, attempt, group + 1)
                row = dict(case=name, layout=side, attempt=attempt, group=group, caller=v["caller"],
                           callee=v["callee"], requested=v["requested"], sites=None, inputs=None,
                           args=None, results=None, last=None, planned=None, form=None, omitted=None,
                           predicted=None, linked=None, bytes=None, extent=None, timing=None,
                           outcome=v["outcome"], cores=0, candidate=False)
                if active is not None:
                    assert (row["caller"], row["callee"]) == (active["caller"], active["callee"])
                    row.update(active)
                rows.append(row)
                active = None
    work = manifest["work"]
    assert end is not None and active is None
    assert cores == work["materializations"], (name, cores, work["materializations"])
    assert sum(r["cores"] for r in rows) == work.get("inline_candidate_materializations", 0)
    assert sum(bool(r["form"]) for r in rows) == work.get("inline_trials", 0)
    assert sum(r["candidate"] for r in rows) == work.get("inline_size_predictions", 0)
    skips = sum(r["outcome"] == "declined-size-prediction" for r in rows)
    assert skips == work.get("inline_size_declines", 0)
    return rows, end


def measure(bins, name, flags):
    args = ["--runtime", "standalone", "-Os", *flags]
    with TemporaryDirectory(dir=WORK) as tmp:
        path = Path(tmp) / "image.xex"
        ordinary = sp.run([bins / "actionc", *args, "-o", path], capture_output=True, check=True)
        image = path.read_bytes()
        for mb in [512, 1024]:
            folder = Path(tmp) / str(mb)
            traced = sp.run([bins / "actionc-emit", *args, "--emit-load", "--trace-mir6502", folder,
                             "--trace-routine", "r0", "--trace-max-bytes", str(mb << 20)],
                            capture_output=True, check=True)
            assert traced.stdout == image, name
            manifest = json.loads((folder / "manifest.json").read_text())
            if manifest["status"] == "complete":
                break
        assert manifest["status"] == "complete", name
        rows, end = groups(folder, name, manifest)
    work = manifest["work"]
    digest = lambda data: hashlib.sha256(data).hexdigest()
    stats = dict(case=name, size=len(image), end=end, sha256=digest(image),
                 diagnostics=digest(ordinary.stderr), candidates=work.get("inline_candidate_materializations", 0),
                 cores=work["materializations"], emissions=work["emission_invocations"])
    return stats, rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bins", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--suite", choices=["audit", "probes", "holdout"], default="audit")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    images, groups_ = [], []
    for name, flags in inputs(args.suite):
        print(name, flush=True)
        try:
            stats, rows = measure(args.bins, name, flags)
        except sp.CalledProcessError as e:
            print(e.stderr.decode(errors="replace")[:800])
            raise
        images.append(stats)
        groups_.extend(rows)
    write(args.output / "images.csv", images)
    write(args.output / "groups.csv", groups_)


if __name__ == "__main__":
    main()
