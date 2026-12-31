"""Join untimed input equality with the same visits in the independent timer and allocator."""
from collections import defaultdict
import csv
from statistics import median
from hashlib import sha256
import json
from pathlib import Path
import subprocess as sp
from tempfile import TemporaryDirectory
import audit

KINDS = {
    "verify.verify_with_binding_phase": "verify",
    "analysis/known_callees.analyze_exit_facts": "exit_facts",
    "materialize.finish_core_callee_tail": "core_tail",
    "analysis/home_definitions.analyze": "home_definitions",
    "analysis/machine_values.analyze_with_known_callees_and_memory_map": "machine_values",
    "analysis/reaching_defs.analyze": "reaching_defs",
}


def routine_names(case, ids):
    # The first snapshot supplies the display names for the expensive routines.
    options = [opt for rid in sorted(ids) for opt in ("--trace-routine", "r" + rid)]
    with TemporaryDirectory(dir=audit.WORK) as tmp:
        dest = Path(tmp) / "trace"
        command = [audit.BASE / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *audit.args(case)[2:], "--trace-mir6502", dest, *options, "--trace-max-bytes",
                   str(32 << 20), "--emit-load"]
        result = sp.run(command, env=audit.ENV, check=True, capture_output=True)
        if sha256(result.stdout).hexdigest() != audit.expected_hash(case):
            raise ValueError(f"{case}: different image when selecting routine names")
        with (dest / "events.jsonl").open() as stream:
            for event in map(json.loads, stream):
                if event["kind"] == "snapshot":
                    names = {str(r["id"]): r["name"] for r in event["data"]["routines"]}
                    if ids <= names.keys():
                        return names
        raise ValueError(f"{case}: missing routine names")


def collect(case):
    root = audit.WORK / case
    events = audit.tree(root / "census.csv")
    order = [(p, label) for p, label, *_ in events]

    def values(name, column):
        rows = audit.tree(root / name)
        if [(p, label) for p, label, *_ in rows] != order:
            raise ValueError(f"{case}: census differs from {name}")
        return [r[column] for r in rows]

    timings = [values(f"timed{n}.csv", 2) for n in range(6)]
    allocations = values("alloc.csv", 3)

    def cost(indices):
        ns = median(sum(sample[i] for i in indices) for sample in timings)
        return round(ns / 1e6, 3), sum(allocations[i] for i in indices)

    with (root / "inputs.csv").open(newline="") as stream:
        inputs = {int(i): (mode, caller, key, versions.split())
                  for i, mode, caller, key, versions in csv.reader(stream)}
    if set(inputs) != {i for i, (_, label) in enumerate(order) if label in KINDS}:
        raise ValueError("unmatched input records")

    # Match the four analyses in the first audit, before reaching
    # definitions were timed. Count nested verification costs once.
    def original(scope):
        return scope.startswith(("verify.", "analysis/")) and "reaching_defs" not in scope

    ancestors, stages = [], []
    seen, previous, prior_bodies = {}, {}, {}
    batches, callers = defaultdict(list), defaultdict(list)
    passes, groups, sites = [], [], []
    local_visits = set()
    routines = defaultdict(list)
    duplicates, outermost = set(), defaultdict(list)
    old_union = []
    for i, (p, label) in enumerate(order):
        names = ancestors[p] if p >= 0 else ()
        ancestors.append(names + (label,))
        stage = audit.STAGE.get(label, stages[p] if p >= 0 else None)
        if label.startswith("core."):
            stage = "core_trials"
        stages.append(stage)
        if original(label) and not any(original(a) for a in names):
            old_union.append(i)
        if i not in inputs:
            continue
        kind = KINDS[label]
        mode, caller, key, bodies = inputs[i]
        signature = (kind, mode, key)
        repeated = signature in seen
        if repeated and kind != "core_tail":
            duplicates.add(i)
            ancestor = p
            while ancestor != -1 and ancestor not in duplicates:
                ancestor = order[ancestor][0]
            if ancestor == -1:
                outermost[kind].append(i)
                outermost["all"].append(i)
        if mode == "local":
            if any(KINDS.get(a) in ("home_definitions", "machine_values", "reaching_defs") for a in names):
                raise ValueError("nested local analyses need exclusive costs")
            local_visits.add(i)
            unit = (kind, bodies[0].split(".")[0])
            callers[kind, caller, names[-1]].append(i)
            routines[kind, unit[1]].append(i)
            categories = (kind, "all_local")
        else:
            unit = (kind, mode)
            earlier = prior_bodies.get(unit)
            passes.append(dict(case=case, event=i, stage=stage, parent=names[-1], analysis=kind,
                               mode=mode, program=key, caller=caller, same_as=seen.get(signature, ""),
                               routines=len(bodies), same_as_previous="" if earlier is None else
                               len(earlier.intersection(bodies)), ms=cost([i])[0], requests=allocations[i]))
            prior_bodies[unit] = set(bodies)
            categories = (kind,)
        for category in categories:
            for scope in ("all", stage):
                batches[category, scope].append((i, repeated, previous.get(unit) == signature))
        previous[unit] = signature
        seen.setdefault(signature, i)

    def stats(rows):
        total = [i for i, _, _ in rows]
        repeat = [i for i, hit, _ in rows if hit]
        last = [i for i, _, hit in rows if hit]
        ms, requests = cost(total)
        again_ms, again_alloc = cost(repeat)
        last_ms, last_alloc = cost(last)
        return dict(calls=len(total), ms=ms, requests=requests, repeats=len(repeat),
                    repeat_ms=again_ms, repeat_requests=again_alloc, consecutive=len(last),
                    consecutive_ms=last_ms, consecutive_requests=last_alloc)

    for (kind, stage), rows in batches.items():
        groups.append(dict(case=case, analysis=kind, stage=stage, **stats(rows)))
    flags = {i: (hit, last) for i, hit, last in batches["all_local", "all"]}
    assert local_visits == set(flags)
    for (kind, caller, parent), ids in callers.items():
        sites.append(dict(case=case, analysis=kind, caller=caller, parent=parent,
                          **stats([(i, *flags[i]) for i in ids])))
    union = []
    for kind, visits in [("original_scope", old_union), *outermost.items()]:
        ms, requests = cost(visits)
        union.append(dict(case=case, scope=kind, calls=len(visits), ms=ms, requests=requests))
    ranked = defaultdict(list)
    for (kind, rid), ids in routines.items():
        ranked[kind].append(dict(case=case, analysis=kind, id=rid,
                                 **stats([(i, *flags[i]) for i in ids])))
    top = [r for rows in ranked.values() for r in sorted(rows, key=lambda x: -x["ms"])[:4]]
    names = routine_names(case, {r["id"] for r in top})
    for row in top:
        row["routine"] = names[row["id"]]
    return groups, passes, sites, union, top


def summarize():
    rows = [collect(c) for c in audit.CASES]
    for name, records in zip(("repeated", "passes", "callers", "overlap", "routines"), zip(*rows)):
        audit.save(name + ".csv", [r for case in records for r in case])
