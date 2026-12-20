"""Compare two placement driver directories and group trace exclusions by MIR home."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def ranges(values):
    result = []
    for value in sorted(values):
        if result and result[-1][1] + 1 == value:
            result[-1][1] = value
        else:
            result.append([value, value])
    return [f"{a:02X}-{b:02X}" if a != b else f"{a:02X}" for a, b in result]


def compare(before, after, name):
    def artifact(root, ext):
        return root / "D" / f"{name}.{ext}"

    hashes = {}
    for ext in ("xex", "output", "json"):
        left, right = artifact(before, ext), artifact(after, ext)
        assert left.read_bytes() == right.read_bytes(), (name, ext)
        hashes[ext] = digest(right)
    report = json.loads(artifact(after, "json").read_bytes())
    assert (report["input"], report["runtime"]) == tuple(name.split("-"))
    assert report["policy"] == "D" and report["bytes"] == artifact(after, "xex").stat().st_size
    original, updated = (json.loads(artifact(root, "events").read_bytes()) for root in (before, after))
    changed = Counter()
    for old, new in zip(original, updated, strict=True):
        if old == new:
            continue
        kind = old["kind"]
        assert kind in ("cross-call-home-ineligible", "cross-call-dependency")
        assert dict(old, data=None) == dict(new, data=None)
        a, b = old["data"], new["data"]
        assert b["reason"] and all(k == "reason" or b[k] == v for k, v in a.items())
        assert b.keys() - a.keys() <= {"callee", "routine_id", "object", "bytes", "summary_blocker",
                                       "other_blockers", "excluded_pool_bytes"}
        changed[kind] += 1

    def rows(kind):
        return [r["data"] for r in updated if r["kind"] == kind]

    # Replanning may renumber MIR operations. Compare the reasons and the
    # number of sites each object lives across, independently of numbering.
    def blocker(call):
        failure = call.get("summary_blocker") or {}
        return (call["callee"], call["reason"], failure.get("routine"), failure.get("reason"))

    homes = {}
    for row in rows("cross-call-home-ineligible"):
        key = row["routine_id"], row["home"]
        calls = Counter(blocker(call) for call in [row, *row.get("other_blockers", [])])
        data = dict(routine=row["routine"], object=row["object"], bytes=row["bytes"],
                    view="expanded" if "expanded_site" in row else "retained", blockers=[])
        for (callee, reason, routine, cause), count in calls.items():
            detail = dict(callee=callee, reason=reason, sites=count)
            if routine:
                detail["summary_blocker"] = dict(routine=routine, reason=cause)
            data["blockers"].append(detail)
        if data["view"] == "retained":
            data["excluded_pool_hex"] = ranges(row["excluded_pool_bytes"])
        previous = homes.setdefault(key, data)
        assert previous == data, (name, key, "planning passes disagree")

    footprints = {}
    for row in rows("cross-call-footprint"):
        footprints.setdefault(row["routine"], Counter())[row["callee"]] += 1
    return dict(bytes=report["bytes"], origin=report["origin"], sha256=hashes,
                events=len(updated), changed_events=changed,
                routine_exclusions=Counter(r["reason"] for r in rows("cross-call-ineligible")),
                inline_events=Counter(r["reason"] for r in rows("source-home-inline")),
                home_events=len(rows("cross-call-home-ineligible")), distinct_homes=len(homes),
                full_sargs_footprints=footprints, homes=list(homes.values()))


def audit(before, after):
    cases = {}
    homes = {}
    for program in ("TN", "Sort", "Kal"):
        for runtime in ("cart", "standalone"):
            name = program + "-" + runtime
            result = compare(before, after, name)
            cases[name] = result
            detail = result.pop("homes")
            group = program if runtime == "cart" or detail == homes[program] else name
            result["home_details"] = group
            homes[group] = detail
    return dict(cases=cases, home_details=homes)


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run without -O so comparison checks are enabled")
    print(json.dumps(audit(Path(sys.argv[1]), Path(sys.argv[2])), indent=2))
