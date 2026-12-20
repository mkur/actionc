"""Summarize six paired TN runs and locate repeated requests at selector boundaries."""
from collections import Counter, defaultdict
from pathlib import Path
from statistics import median
import hashlib
import json
import runpy
import subprocess
import sys


BENCH = Path(__file__).resolve().parents[1]
previous = runpy.run_path(str(BENCH / "6502-tn-post-scheduling/summarize.py"))
load, digest, ms = (previous[k] for k in ("load", "digest", "ms"))


def classify(path):
    if any(label.startswith("pre_field/") for label in path):
        return "pre_fields"
    return previous["work"](path)


def kind(event):
    key, _, _, path, _, _ = event
    if key.startswith("analysis/"):
        return path.split(">")[-1]
    if key.startswith("verify/"):
        return "pre_emission" if "/PreEmission/" in key else "other_checks"
    assert key.startswith("emit/")
    return "physical" if "/true/" in key else "plain"


def identity(event):
    key, program, refs = event[:3]
    assert program is not None
    return key, program, tuple(refs)


def requests(census, runs):
    events = census["calls"]
    bounds = census["boundaries"]
    sites = dict(census["sites"])
    assert set(sites) == {i for i, e in enumerate(events) if e[0].startswith("analysis/")}
    for run in runs:
        assert run["sites"] == census["sites"]
        assert [x[:2] for x in run["boundaries"]] == [x[:2] for x in bounds]
        assert all(e[1] is None for e in run["calls"])
    # The original summarizer checks the complete key and call path sequence.
    repeated = previous["repeats"](census, runs)

    def cost(indices):
        # Exclude nested observations, e.g. a callee solve inside a verifier.
        times = [sum(run["calls"][i][4] - run["calls"][i][5] for i in indices) for run in runs]
        return dict(calls=len(indices), own_ms=ms(median(times)))

    seen = set()
    duplicates = set()
    for i, event in enumerate(events):
        token = identity(event)
        if token in seen:
            duplicates.add(i)
        seen.add(token)

    # Count the first matching request for each key in the next selector.
    # An intermediate rejected candidate cannot supply the incoming program.
    assert len(bounds) % 2 == 0
    transitions = []
    matches = set()
    groups = defaultdict(set)
    last = None
    for (a, family, before), (b, end, after) in zip(bounds[::2], bounds[1::2]):
        assert family == end and before is not None and after is not None
        assert all("family_" + family in e[3].split(">") for e in events[a:b])
        if a == b:
            last = None
            continue
        image = "placed" if "resume_output" in events[a][3].split(">") else "initial"
        if last and last[0] == image:
            _, start, stop, prior, source, selected = last
            assert stop == a and selected == before
            outputs = {identity(e) for e in events[start:stop] if e[1] == selected}
            hits = []
            for i in range(a, b):
                token = identity(events[i])
                if token in outputs:
                    outputs.remove(token)
                    hits.append(i)
            change = "unchanged" if selected == source else "changed"
            transitions.append(dict(image=image, prior=prior, next=family, prior_output=change,
                                    matches=[kind(events[i]) for i in hits], **cost(hits)))
            for i in hits:
                groups[change].add(i)
                groups[change + "/" + kind(events[i])].add(i)
                groups[kind(events[i])].add(i)
                groups[image].add(i)
                if family == "CheckedRanges":
                    groups["into_checked_ranges"].add(i)
            matches.update(hits)
        last = image, a, b, family, before, after

    assert matches <= duplicates
    assert all(previous["VERIFY"] in events[i][3].split(">") for i in groups["source-homes"])
    checks = groups["pre_emission"]
    nested = groups["source-homes"]
    assert all(i - 1 in checks for i in nested)
    for run in runs:
        calls = run["calls"]
        assert all(calls[i][5] == (calls[i + 1][4] if i + 1 in nested else 0) for i in checks)
    verify_ms = ms(median(sum(r["calls"][i][4] for i in checks) for r in runs))
    by_owner = defaultdict(set)
    for i in sites:
        path = events[i][3].split(">")
        owner = next((name for tag, name in [(previous["VERIFY"], "verification"),
                                             ("validate", "preservation_replay"),
                                             ("materialize_core", "core")]
                      if tag in path), None)
        if owner is None:
            owner = "selector" if any(p.startswith("family_") for p in path) else "other"
        by_owner[owner + "/" + kind(events[i])].add(i)
    callees = {k: dict(total=cost(v), repeat=cost(v & duplicates), adjacent=cost(v & matches))
               for k, v in sorted(by_owner.items())}
    return dict(repeated_inputs=repeated, all_repeats=cost(duplicates),
                repeated_callees=cost(duplicates.intersection(sites)),
                adjacent=cost(matches), adjacent_callees=cost(matches.intersection(sites)),
                adjacent_verification_inclusive_ms=verify_ms,
                adjacent_by_group={k: cost(v) for k, v in sorted(groups.items())},
                transitions=transitions, callee_owners=callees)


def summarize(d):
    runs = [load(d / f"{i}-profile.json") for i in range(1, 7)]
    census = load(d / "equal.json")
    reference = load(BENCH / "6502-lazy-prehome/measurements.json")
    assert not census["counters"].get("failed_checks")
    for run in runs:
        assert run["counters"] == census["counters"]
        assert [(k, v[0]) for k, v in run["paths"]] == [(k, v[0]) for k, v in census["paths"]]
    counts = Counter()
    for path, (n, _, _) in census["paths"]:
        counts[path.split(">")[-1]] += n
    tables = [previous["breakdown"](run, classify) for run in runs]
    times = defaultdict(dict)
    for key in sorted(tables[0]):
        section, label = key.split("/", 1)
        times[section][label] = ms(median(t[key] for t in tables))
    names = reference["analysis_columns"]

    def field(tag):
        values = [sum(ns for path, (_, ns, _) in r["paths"] if path.endswith(">" + tag)) for r in runs]
        return dict(builds=counts[tag], ms=ms(median(values)))

    fields = {k: field("pre_field/" + k) for k in names}
    post = {k: field(k) for k in sorted(previous["POST"])}
    times["pre_constructor"] = times.pop("pre_home")

    source = "".join(f"{p} {digest(p)}\n" for p in sorted(Path("src").rglob("*.rs")))
    fingerprint = hashlib.sha256(source.encode()).hexdigest()
    inputs = {f: digest(Path(f)) for f in ("samples/tn/modern/TN.ACT", "samples/tn/modern/LIB.ACT",
                                          "embedded/modules/sys.act")}
    artifact = d / "base/D/TN-cart"
    hashes = {}
    for ext in ("xex", "output", "events", "json"):
        expected = artifact.with_suffix("." + ext)
        for variant in ["verified", "rechecked", "variant"]:
            assert (d / variant / "D" / expected.name).read_bytes() == expected.read_bytes()
        hashes[ext + "_sha256"] = digest(expected)
    report = load(artifact.with_suffix(".json"))
    assert all(census["counters"][k] == v for k, v in report["work"].items())
    assert (report["input"], report["origin"], report["policy"], report["runtime"]) == ("TN", 0x2c00, "D", "cart")
    checks = dict(source=fingerprint == reference["rust_tree_sha256"]["c"],
                  inputs=all(reference["input_sha256"][k] == v for k, v in inputs.items()),
                  artifacts=all(reference["comparisons"]["D/TN-cart.xex"][k] == v for k, v in hashes.items()))
    if checks["source"] and checks["inputs"]:
        assert checks["artifacts"]
        assert [fields[k]["builds"] for k in names] == reference["pre_home"]["TN"]["builds"]["c"]
    release = [load(d / f"{i}-release.json") for i in range(1, 7)]
    profiled = [round(dict(r["paths"])["total"][1] / 1e9, 6) for r in runs]
    metrics = requests(census, runs)
    hits = [line.split()[1] for line in (d / "recheck.log").read_text().splitlines()
            if line.startswith("recheck ")]
    expected = [t["next"] for t in metrics["transitions"] if "pre_emission" in t["matches"]]
    # The comparison driver runs both untraced and traced compilation.
    assert hits == expected * 2
    return dict(revision=subprocess.check_output(["git", "rev-parse", "--short=8", "HEAD"], text=True).strip(),
                rustc=subprocess.check_output(["rustc", "--version"], text=True).strip(),
                qualification_match=checks, rust_tree_sha256=fingerprint, inputs=inputs, artifact_sha256=hashes,
                case={k: report[k] for k in ("input", "origin", "policy", "runtime", "bytes")},
                release_seconds=release, profile_seconds=profiled, work=census["counters"],
                counts={k: counts[k] for k in ("pre_snapshot", "pre_driver", "post_driver",
                        "new_with_known_callees_and_memory_map", "solve_exit_facts", previous["VERIFY"],
                        previous["EMIT"], previous["SIZE"], previous["PROBE"])},
                ms=times, pre_home=fields, post_home=post, **metrics,
                control=load(d / "control.json")["TN"])


if __name__ == "__main__":
    print(json.dumps(summarize(Path(sys.argv[1])), indent=2))
