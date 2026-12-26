"""Validate the linked controls and tabulate the disposable selector runs."""
from collections import defaultdict
import csv
from hashlib import sha256
import json
from pathlib import Path
import sys

out = Path(sys.argv[1])
here = Path(__file__).resolve().parent
reference = Path("docs/benchmarks/6502-generalized-outlining")


def read(name):
    with (reference / name).open(newline="") as stream:
        return {r["case"]: r for r in csv.DictReader(stream)}


def write(name, rows):
    with (here / name).open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def signature(g):
    return g["form"], g["ops"], g["target"], tuple(map(tuple, g["sites"]))


def estimate(r):
    return sum(g["estimate"] for g in r["groups"])


base, counts = read("images.csv"), read("selection.csv")
assert len(base) == 32 and base.keys() == counts.keys()
matrix, details, groups = [], [], []
variants = defaultdict(list)
inventory = None
for case, b in base.items():
    folder = out / case
    records = json.loads((folder / "study.json").read_text())
    control = records[0]
    keys = [(r["variant"], r["mask"]) for r in records]
    if inventory is None:
        inventory = keys
    assert keys == inventory and keys[0] == ("release", 0) and len(keys) == len(set(keys))
    reference_bytes = (folder / "control.xex").read_bytes()
    assert reference_bytes == (folder / "release.xex").read_bytes()
    assert sha256(reference_bytes).hexdigest() == b["final_sha256"], case
    assert len(reference_bytes) == int(b["final_bytes"])
    assert (folder / "byte_call.xex").read_bytes() == (folder / "callee_math.xex").read_bytes()
    assert control["windows"] == [int(counts[case][k + "_windows"]) for k in ("tail", "leaf", "call")]
    assert control["closed"] == (counts[case]["closed"] == "True")
    original = {signature(g) for g in control["groups"]}
    row = dict(case=case, origin=b["origin"], baseline=len(reference_bytes))
    changed = {}
    for r in records:
        name = r["variant"]
        data = (folder / (name + ".xex")).read_bytes()
        assert len(data) == r["bytes"]
        delta = len(reference_bytes) - len(data)
        if name != "release":
            row[name] = delta
        calls = [g for g in r["groups"] if g["form"] == "call"]
        required = {tuple(key): (target, bits) for key, _, target, bits in r["calls"]}
        assert len(required) == len(r["calls"])
        # The additional byte-only test is structural. Its exact coverage is
        # recorded in windows and successful sites, not in the coarse bitset.
        eligible = "" if r["mask"] & 32768 else sum(
            not bits & ~r["mask"] for _, bits in required.values())
        item = dict(case=case, variant=name, decision=r["decision"], saved=delta,
                    bytes=len(data), identical=int(data == reference_bytes), end=r["end"],
                    relocations=r["relocations"], estimate_delta=estimate(r) - estimate(control),
                    tail_windows=r["windows"][0], leaf_windows=r["windows"][1],
                    call_windows=r["windows"][2], unprofitable_calls=r["unprofitable"][2],
                    tested_sites=len(required), eligible_sites=eligible,
                    call_groups=len(calls), call_sites=sum(len(g["sites"]) for g in calls),
                    conflicts=r["conflicts"], sha256=sha256(data).hexdigest(), failure=r["failure"])
        details.append(item)
        variants[name].append(item)
        if r["decision"] != "accepted":
            continue
        for g in r["groups"]:
            k = signature(g)
            if k in original:
                continue
            if k not in changed:
                callee_mask = ""
                if g["target"]:
                    evidence = {required[(owner, block, start + g["ops"] - 1)]
                                for owner, block, start in g["sites"]}
                    assert len(evidence) == 1
                    target, callee_mask = evidence.pop()
                    assert target == g["target"]
                changed[k] = dict(case=case, form=g["form"], first=g["first"], target=g["target"],
                                  callee_mask=callee_mask, features=g["features"], ops=g["ops"], width=g["bytes"],
                                  count=len(g["sites"]), estimate=g["estimate"],
                                  sites=" ".join(".".join(map(str, s)) for s in g["sites"]),
                                  variants=[])
            changed[k]["variants"].append(name)
    for g in changed.values():
        groups.append(dict(g, variants=" ".join(g["variants"])))
    matrix.append(row)

summary = []
for name, mask in inventory:
    rows = variants[name]
    assert len(rows) == len(base)
    totals = {k: sum(r[k] for r in rows) for k in
              ("call_windows", "unprofitable_calls", "call_groups", "call_sites")}
    totals["tested_sites"] = sum(r["tested_sites"] for r in rows)
    totals["eligible_sites"] = "" if mask & 32768 else sum(r["eligible_sites"] for r in rows)
    summary.append(dict(variant=name, mask=mask, saved=sum(r["saved"] for r in rows),
                        excluding_tndbg=sum(r["saved"] for r in rows if not r["case"].startswith("tndbg-")),
                        smaller=sum(r["saved"] > 0 for r in rows),
                        identical=sum(r["identical"] for r in rows),
                        same_size_changed=sum(r["saved"] == 0 and not r["identical"] for r in rows),
                        larger=sum(r["saved"] < 0 for r in rows),
                        rollbacks=sum(r["decision"] not in ("accepted", "none") for r in rows),
                        **totals))

write("matrix.csv", matrix)
write("summary.csv", summary)
write("decisions.csv", details)
write("groups.csv", groups)
print(len(matrix), "images,", len(summary), "variants,", len(groups), "distinct new groups")

for directory, variant in zip(sys.argv[2:], ["shortlist", "direct_callee"]):
    vm = Path(directory)
    for name in ("TN", "TNDBG"):
        for runtime, suffix in (("ActionCart", "cart"), ("Standalone", "standalone")):
            case = name.lower() + "-" + suffix
            assert (vm / f"{name}.ACT-{runtime}-Size.xex").read_bytes() == (out / case / (variant + ".xex")).read_bytes()
    print("All four size VM images match", variant)
