"""Summarize six paired TN runs and an independent structural equality census."""
from collections import Counter, defaultdict
from pathlib import Path
from statistics import median
import hashlib
import json
import subprocess
import sys


CALLEE = "analyze_exit_facts"
VERIFY = "verify_with_binding_phase"
EMIT = "emit_program_with_reference_programs_traced"
SIZE = "emitted_size_for_layout_traced"
PROBE = "emission_probe_for_layout_traced"
POST = {"new_with_known_callees_and_memory_map", "home_definitions", "home_liveness",
        "machine_liveness", "machine_values", "param_availability"}


def load(path):
    return json.loads(path.read_text())


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def ms(ns):
    return round(ns / 1e6, 3)


def work(path):
    for name, category in [(CALLEE, "callee"), (VERIFY, "other_verification"),
                           (EMIT, "other_emission"), ("pre_snapshot", "pre_snapshot")]:
        if name in path:
            return category
    if POST.intersection(path):
        return "post_snapshot"
    if "pre_driver" in path:
        return "other_pre_driver"
    if "post_driver" in path:
        return "other_post_driver"
    if "generate_output_impl" not in path:
        return "frontend_and_packaging"
    return "remaining_backend"


def phase(path):
    if "captured_comparisons" in path:
        for step in ["comparison_baseline", "comparison_proposal", "comparison_recheck"]:
            if step in path:
                return step
        return "comparison_other"
    resume = "cross-call-homes" in path
    for step in ["finish_materialization", "finish_emission_preparation", "finalize_output"]:
        if step in path:
            return ("resumed_" if resume else "initial_") + step
    if "resume_output" in path:
        return "resumed_core_and_helpers"
    if "propose" in path:
        return "placement_discovery"
    if "select_output" in path:
        return "placement_other"
    return "other"


def breakdown(sample, classify=work):
    rows = Counter()
    for name, (calls, elapsed, own) in sample["paths"]:
        path = name.split(">")
        rows["work/" + classify(path)] += own
        rows["phase/" + phase(path)] += own
        if path[-1].startswith("family_"):
            prefix = "resumed" if "resume_output" in path else "initial"
            rows["late/" + prefix + "/" + path[-1][7:]] += elapsed
        if path[-1] == "pre_snapshot":
            parent = "driver" if "pre_driver" in path else "outside_driver"
            rows["pre_home/" + parent] += elapsed
        if path[-1] == "validate":
            rows["replay/" + ("resumed" if "resume_output" in path else "initial")] += elapsed
        if path[-1] in (CALLEE, VERIFY, EMIT, SIZE, PROBE, "validate", "select",
                        "materialize_core", "solve_exit_facts", "cross-call-homes"):
            rows["inclusive/" + path[-1]] += elapsed
        if CALLEE in path:
            for label in ["value_flow", "analyze_register_preservation", "summarize_routine_reads",
                          "summarize_routine_writes"]:
                if label in path:
                    rows["callee/" + label] += own
                    break
            else:
                rows["callee/other"] += own
    total = dict(sample["paths"])["total"][1]
    for prefix in ("work/", "phase/"):
        assert sum(v for k, v in rows.items() if k.startswith(prefix)) == total
    assert sum(v for k, v in rows.items() if k.startswith("callee/")) == rows["work/callee"]
    return rows


def repeats(census, runs):
    # The nth timed request is matched to the nth untimed request. Check
    # the complete key and call path sequence before using the MIR IDs.
    for run in runs:
        assert [(e[0], e[3]) for e in run["calls"]] == [(e[0], e[3]) for e in census["calls"]]
    groups = defaultdict(list)
    for i, (key, program, refs, path, _, _) in enumerate(census["calls"]):
        assert program is not None
        if key.startswith("analysis/"):
            kind = path.split(">")[-1]
        elif key.startswith("verify/"):
            kind = "pre_emission" if "/PreEmission/" in key else "other_checks"
        else:
            kind = "physical" if "/true/" in key else "plain"
        groups[kind].append((i, (key, program, tuple(refs))))
    result = {}
    for kind, entries in groups.items():
        seen = set()
        repeated = set()
        for i, identity in entries:
            if identity in seen:
                repeated.add(i)
            seen.add(identity)
        def elapsed(run, subset):
            return sum(run["calls"][i][4] - run["calls"][i][5] for i, _ in entries
                       if subset is None or i in subset)
        result[kind] = dict(calls=len(entries), distinct=len(seen),
                            own_ms=ms(median(elapsed(r, None) for r in runs)),
                            repeat_ms=ms(median(elapsed(r, repeated) for r in runs)))
    return result


def summarize(d):
    runs = [load(d / f"{i}-profile.json") for i in range(1, 7)]
    census = load(d / "equal.json")
    assert all(r["counters"] == census["counters"] for r in runs)
    counts = Counter()
    for path, (n, _, _) in census["paths"]:
        counts[path.split(">")[-1]] += n
        if path.endswith(">pre_snapshot") and "pre_driver" in path.split(">"):
            counts["driver_pre_snapshots"] += n
    assert not census["counters"].get("failed_checks")
    for run in runs:
        assert [(k, v[0]) for k, v in run["paths"]] == [(k, v[0]) for k, v in census["paths"]]
    tables = [breakdown(r) for r in runs]
    times = defaultdict(dict)
    for key in sorted(tables[0]):
        section, label = key.split("/", 1)
        times[section][label] = ms(median(t[key] for t in tables))
    fields = {}
    for name, (made, _, unused, _) in census["fields"].items():
        rows = [r["fields"][name] for r in runs]
        assert all((v[0], v[2]) == (made, unused) for v in rows)
        fields[name] = dict(made=made, read=made-unused, ms=ms(median(v[1] for v in rows)),
                            unused_ms=ms(median(v[3] for v in rows)))
    reference = load(Path(__file__).resolve().parents[1] / "6502-compile-time/measurements.json")
    inputs = {f: digest(Path(f)) for f in reference["input_sha256"]
              if f in ("samples/tn/modern/TN.ACT", "samples/tn/modern/LIB.ACT", "embedded/modules/sys.act")}
    assert len(inputs) == 3
    source = "".join(f"{p} {digest(p)}\n" for p in sorted(Path("src").rglob("*.rs")))
    fingerprint = hashlib.sha256(source.encode()).hexdigest()
    same_source = fingerprint == reference["rust_tree_sha256"]["final"]
    same_inputs = all(reference["input_sha256"][f] == h for f, h in inputs.items())
    artifact = d / "base/D/TN-cart"
    qualified = reference["comparisons"]["D/TN-cart.xex"]
    hashes = {}
    for ext in [".xex", ".output", ".events", ".json"]:
        expected = artifact.with_suffix(ext)
        hashes[ext] = digest(expected)
        for directory in ["verified", "variant"]:
            assert (d / directory / "D" / expected.name).read_bytes() == expected.read_bytes()
    same_result = hashes[".xex"] == qualified["xex_sha256"] and hashes[".output"] == qualified["output_sha256"]
    if same_source and same_inputs:
        assert same_result
    report = load(artifact.with_suffix(".json"))
    assert all(census["counters"][k] == v for k, v in report["work"].items())
    release = [load(d / f"{i}-release.json") for i in range(1, 7)]
    profile = [round(dict(r["paths"])["total"][1]/1e9, 6) for r in runs]
    revision = subprocess.check_output(["git", "rev-parse", "--short=8", "HEAD"], text=True).strip()
    return dict(revision=revision, rustc=subprocess.check_output(["rustc", "-V"], text=True).strip(),
                qualification_match=dict(source=same_source, inputs=same_inputs, result=same_result),
                rust_tree_sha256=fingerprint, inputs=inputs, artifact_sha256=hashes,
                case={k: report[k] for k in ("input", "policy", "origin", "runtime", "bytes")},
                release_seconds=release, profile_seconds=profile, work=census["counters"],
                counts={k: counts[k] for k in ("pre_snapshot", "driver_pre_snapshots", "pre_driver", "post_driver", VERIFY,
                                               EMIT, SIZE, PROBE, "validate", "solve_exit_facts")},
                ms=times, pre_home=fields,
                unused_pre_home_ms=ms(median(sum(v[3] for v in r["fields"].values()) for r in runs)),
                repeated_inputs=repeats(census, runs),
                distinct_emitted_programs=len({r[1] for r in census["calls"] if r[0].startswith("emit/")}),
                control=load(d / "control.json")["TN"])


if __name__ == "__main__":
    print(json.dumps(summarize(Path(sys.argv[1])), indent=2))
