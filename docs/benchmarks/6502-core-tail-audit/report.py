"""Join exact routine comparisons, time, and allocation requests by event."""
from collections import defaultdict
import csv
from statistics import median
import json
from pathlib import Path
import subprocess as sp
from tempfile import TemporaryDirectory

from probe import WORK, audit, cli


def routine_names(case, ids):
    # Some IDs first appear after the CLI has bound named trace filters.
    # An unfiltered trace includes these names in the core input snapshot.
    with TemporaryDirectory(dir=WORK) as tmp:
        path = Path(tmp) / "trace"
        command = [audit.BASE / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *cli.args(case)[2:], "--trace-mir6502", path, "--trace-max-bytes",
                   str(128 << 20), "--emit-load"]
        image = sp.check_output(command, env=cli.ENV)
        if image != (cli.folder("default", case) / "xex").read_bytes():
            raise ValueError(f"{case} routine names trace changed the image")
        names = {}
        with (path / "events.jsonl").open() as stream:
            for event in map(json.loads, stream):
                if event["kind"] == "snapshot":
                    names.update({str(r["id"]): r["name"] for r in event["data"]["routines"]})
                    if ids <= names.keys():
                        return names
        raise ValueError(f"{case} missing {ids - names.keys()}")


def read(case):
    root = WORK / case
    events = audit.tree(root / "census.csv")
    order = [(p, label) for p, label, *_ in events]

    def values(name, column):
        rows = audit.tree(root / name)
        if [(p, label) for p, label, *_ in rows] != order:
            raise ValueError(f"{case} event order differs in {name}")
        return [r[column] for r in rows]

    timings = [values(f"timed{n}.csv", 2) for n in range(6)]
    allocations = values("alloc.csv", 3)
    versions = defaultdict(dict)
    context = {}
    with (root / "versions.csv").open(newline="") as stream:
        for index, tag, *items in csv.reader(stream):
            event = int(index)
            if tag in ("i", "o"):
                v = dict(x.split(".") for x in items)
                assert len(v) == len(items) and tag not in versions[event]
                versions[event][tag] = v
            else:
                assert order[event][1] == "tail"
                key = event, int(items[0])
                ref = context.setdefault(key, {"stats": set()})
                if tag in ("first", "last"):
                    ref[tag] = (*[int(x == "true") for x in items[1:4]], set(items[4:]))
                elif tag == "stats":
                    if items[2] == "true":
                        ref[tag].add(items[1])
                else:
                    assert tag in ("before", "after")
                    ref[tag] = set(items[1:])

    def cost(ids):
        ids = list(ids)
        return (round(median(sum(sample[i] for i in ids) for sample in timings) / 1e6, 3),
                sum(allocations[i] for i in ids))

    return order, versions, context, cost


def visits(order):
    owner = {"selection.fixed": "initial", "preparation/leaf.bind_initial": "binding",
             "materialize/inlining.materialize_traced": "Inline"}
    runs = []
    for i, (parent, label) in enumerate(order):
        if label == "read.lower":
            caller = order[parent][1]
            family = caller.removeprefix("core.") if caller.startswith("core.") else owner[caller]
            runs.append((family, defaultdict(list)))
        if not runs or label.startswith(("core.", "preparation/", "materialize/")):
            continue
        by_name = runs[-1][1]
        if label.startswith(("structural.", "cleanup.")) and order[parent][1].startswith("local."):
            label = "local." + label
        by_name[label].append(i)
    for _, run in runs:
        assert len(run["tail"]) == len(run["read.scope"]) == len(run["read.lower"]) == 1
    assert runs[0][0] == "initial" and runs[-1][0] == "binding"
    return runs


def collect(case, tables):
    order, versions, context, cost = read(case)
    runs = visits(order)
    tails = [run["tail"][0] for _, run in runs]
    stages = ["initial"] + ["trials"] * (len(tails) - 2) + ["binding"]
    totals = defaultdict(list)
    spans = defaultdict(list)
    positions = {}
    snapshots = []
    for j, (family, run) in enumerate(runs):
        stage = stages[j]
        current = {}
        for label, events in run.items():
            spans[stage, label].extend(events)
            if label == "group.pre_remap":
                bucket = "pre_remap"
            elif label.startswith("late."):
                bucket = "late"
            elif label.startswith("global."):
                bucket = "program_mutations"
            elif label.endswith("_facts"):
                bucket = "callee_facts"
            elif label.endswith("_layout"):
                bucket = "layouts"
            elif label in ("early.parameter_homes", "early.dead_arithmetic"):
                bucket = "other_early"
            else:
                bucket = label
            totals[stage, bucket].extend(events)
            for i in events:
                positions[i] = j
                if label.startswith("read."):
                    continue
                v = versions[i]
                assert v["i"].keys() == v["o"].keys()
                for r in v["i"]:
                    assert (label, r) not in current
                    current[label, r] = v["i"][r], v["o"][r]
        snapshots.append(current)
    assert set(versions) == {i for i in positions if not order[i][1].startswith("read.")}

    def describe(ids):
        # Program scopes get one cost and a count of all constituent routines.
        # Only attribute subset costs when the event covers a single routine.
        changed, same, replay, diverged, routines = 0, 0, 0, 0, 0
        equal_costs, no_change = [], []
        for i in ids:
            j = positions[i]
            label = order[i][1]
            if i not in versions:
                continue
            v = versions[i]
            for r, entry in v["i"].items():
                routines += 1
                result = v["o"][r]
                changed += entry != result
                if len(v["i"]) == 1 and entry == result:
                    no_change.append(i)
                if j == 0 or label.startswith("local.") or order[order[i][0]][1].startswith("local."):
                    continue
                prior = snapshots[j-1][label, r]
                if prior[0] == entry:
                    same += 1
                    if prior[1] != result:
                        diverged += 1
                    else:
                        replay += entry != result
                        if len(v["i"]) == 1:
                            equal_costs.append(i)
        ms, requests = cost(ids)
        split = routines == len(ids)
        return dict(calls=len(ids), ms=ms, requests=requests, routine_visits=routines,
                    changed=changed, same_input=same, repeated_changes=replay,
                    different_result=diverged, same_pair_ms=cost(equal_costs)[0] if split else "",
                    no_change_ms=cost(no_change)[0] if split else "")

    for (stage, label), ids in spans.items():
        if label.startswith("local.") and label.count(".") > 1:
            continue
        tables["passes"].append(dict(case=case, stage=stage, scope=label, **describe(ids)))

    for stage in dict.fromkeys(stages):
        for label in ("read.lower", "read.scope", "tail", "pre_remap", "other_early",
                      "program_mutations", "layouts", "callee_facts", "late", "read.verify"):
            tables["stages"].append(dict(case=case, stage=stage, scope=label,
                                        **describe(totals[stage, label])))

    coverage = defaultdict(list)
    whole = defaultdict(list)
    for j, (family, run) in enumerate(runs):
        t = tails[j]
        info = describe([t])
        def changes_from_initial(side):
            initial = versions[tails[0]][side]
            return sum(initial[r] != v for r, v in versions[t][side].items())

        tables["visits"].append(dict(case=case, visit=family, lowered=len(run["local.compile"]),
                                    lower_ms=cost(run["read.lower"])[0],
                                    input_vs_initial=changes_from_initial("i"),
                                    output_vs_initial=changes_from_initial("o"), **info))
        if not j:
            continue
        ids = versions[t]["i"].keys()
        by_id = {next(iter(versions[i]["i"])): i for i in run["group.pre_remap"]}
        assert ids == by_id.keys()
        for reference, k in [("previous", j - 1), ("initial", 0)]:
            old = tails[k]
            ctx = context[t, old]
            cfg, layout, facts, local = ctx["first"]
            _, final_layout, final_facts, _ = ctx["last"]
            same = {r for r in ids if snapshots[j]["group.pre_remap", r][0] ==
                    snapshots[k]["group.pre_remap", r][0]}
            match = same & ctx["before"] & local if cfg and facts else set()
            different = {r for r in match if snapshots[j]["group.pre_remap", r][1] !=
                         snapshots[k]["group.pre_remap", r][1]}
            indices = [by_id[r] for r in match]
            coverage[stages[j], reference].extend(indices)
            if layout:
                whole[stages[j], reference].extend(indices)
            ms, requests = cost(indices)
            tables["contexts"].append(dict(case=case, visit=family, reference=reference,
                same_config=cfg, same_full_layout=layout, same_facts=facts,
                same_local_layout=len(local), same_routine=len(same), matching=len(match),
                ms=ms, requests=requests, changed_output=len(different),
                changed_tracker=len(match - ctx["after"]), changed_records=len(match - ctx["stats"]),
                same_final_layout=final_layout, same_final_facts=final_facts))

    for (stage, reference), indices in coverage.items():
        ms, requests = cost(indices)
        full = whole[stage, reference]
        changed = [i for i in indices if versions[i]["i"] != versions[i]["o"]]
        tables["coverage"].append(dict(case=case, stage=stage, reference=reference,
                                       matching=len(indices), ms=ms, requests=requests,
                                       changed=len(changed), changed_ms=cost(changed)[0],
                                       full_layout=len(full), full_layout_ms=cost(full)[0]))

    names = routine_names(case, set(versions[tails[0]]["i"]))
    for r in sorted(names, key=int):
        if r not in versions[tails[0]]["i"]:
            continue

        def changes(label, side=None):
            result = []
            for j in range(1, len(runs) - 1):
                pair = snapshots[j][label, r]
                changed = pair[0] != pair[1] if side is None else pair[side] != snapshots[0][label, r][side]
                if changed:
                    result.append(runs[j][0])
            return " ".join(result)

        work = [i for _, run in runs[1:-1] for i in run["group.pre_remap"] if r in versions[i]["i"]]
        ms, requests = cost(work)
        tables["routines"].append(dict(case=case, routine=r, name=names[r],
            entry_vs_initial=changes("tail", 0), exit_vs_initial=changes("tail", 1),
            structural=changes("early.structural"), cleanup=changes("early.cleanup"),
            tail=changes("tail"), pre_remap_ms=ms, requests=requests))


if __name__ == "__main__":
    tables = defaultdict(list)
    for case in cli.CASES:
        collect(case, tables)
    for table, rows in tables.items():
        cli.save(table + ".csv", rows)
