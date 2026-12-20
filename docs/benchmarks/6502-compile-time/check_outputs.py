"""Compare artifacts produced by the analysis reuse driver."""
from pathlib import Path
import hashlib
import json
import sys


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def decisions(base):
    report = json.loads(base.with_suffix(".json").read_text())
    events = json.loads(base.with_suffix(".events").read_text())
    # Attempts have different sequence numbers once a trial is removed.
    selection = [e["data"] for e in events if e["kind"] == "selection"]
    outcome = [(e["kind"], e["data"]) for e in report["decisions"]]
    return report["work"], selection, outcome, events


def check_trace(name, before, after, removed):
    """Keep the original baseline, surviving proposal and both matching costs."""
    if before == after:
        return
    choice, = [e for e in before if e["kind"] == "selection"
               and e["data"]["stage"] == "captured_comparisons"]
    children = [e for e in before if e["kind"] == "attempt-start"
                and e["data"].get("parent") == choice["attempt"]]
    sources = [e["id"] for e in children if e["data"]["stage"] == "source-materialization"]
    base, trial, final = [e["id"] for e in children if e["data"]["purpose"] == "cost"]
    if removed:
        # The old baseline cost ran between proposals. Move it next to
        # the surviving proposal cost and drop the discarded trial.
        _, discarded, kept = sources
        before = before[:discarded] + before[kept:final] + before[base:trial] + before[final:]
    else:
        # SORT measured the same proposal twice before the final gate.
        if len(sources) != 2 or before[trial]["data"] != before[final]["data"]:
            raise ValueError((name, "unexpected cost replay"))
        before = before[:final] + before[choice["id"]:]
    if len(before) != len(after):
        raise ValueError((name, "trace length"))
    events = {a["id"]: b["id"] for a, b in zip(before, after)}
    attempts = {a["attempt"]: b["attempt"] for a, b in zip(before, after)}
    if len(set(attempts.values())) != len(attempts):
        raise ValueError((name, "attempt identity"))
    for a, b in zip(before, after):
        expected = dict(a, id=events[a["id"]], attempt=attempts[a["attempt"]], data=a["data"].copy())
        data = expected["data"]
        for key in ["snapshot", "from_snapshot", "to_snapshot", "returned_snapshot", "selection_event"]:
            if data.get(key) is not None:
                data[key] = events[data[key]]
        if "equivalent_source_snapshots" in data:
            data["equivalent_source_snapshots"] = [events[i] for i in data["equivalent_source_snapshots"]]
        if a["kind"] == "attempt-start" and data.get("parent") is not None:
            data["parent"] = attempts[data["parent"]]
        if expected != b:
            raise ValueError((name, "trace event", a["id"], b["id"]))


def compare(reference, candidate):
    results = {}
    def cases(path):
        return {p.relative_to(path) for p in path.glob("*/*.xex")}
    if not cases(reference) or cases(reference) != cases(candidate):
        raise ValueError("Missing or unexpected comparison cases")
    for before in sorted(reference.glob("*/*.xex")):
        name = before.relative_to(reference)
        after = candidate / name
        for ext in [".xex", ".output"]:
            if before.with_suffix(ext).read_bytes() != after.with_suffix(ext).read_bytes():
                raise ValueError((name, ext))
        old, selected, trials, original = decisions(before)
        new, choices, actual, updated = decisions(after)
        if selected != choices:
            raise ValueError((name, "selection", selected, choices))
        removed = old["materializations"] - new["materializations"]
        retries = 0
        if removed:
            # The second core was the unfiltered proposal. The staged
            # policy can also have a tail retry within that same core.
            starts = [i for i, (kind, _) in enumerate(trials)
                      if kind == "core-callee-first-publication"]
            if removed != 1 or len(starts) < 3 or not any(
                d["stage"] == "captured_comparisons" and d["outcome"] == "partial"
                for d in selected
            ):
                raise ValueError((name, "unexpected core count"))
            skipped = trials[starts[1]:starts[2]]
            if any(k != "core-callee-contract-declined" for k, _ in skipped[1:]):
                raise ValueError((name, skipped))
            retries = len(skipped) - 1
            del trials[starts[1]:starts[2]]
        if trials != actual:
            raise ValueError((name, "decisions", trials, actual))
        if old.get("core_callee_scope_fallbacks", 0) - new.get("core_callee_scope_fallbacks", 0) != retries:
            raise ValueError((name, "tail retries"))
        for key in ["cross_call_home_trials", "parameter_home_trials",
                    "late_cleanup_preservation_replays"]:
            if old.get(key) != new.get(key):
                raise ValueError((name, key))
        check_trace(name, original, updated, removed)
        results[str(name)] = dict(xex_bytes=after.stat().st_size, xex_sha256=digest(after),
                                  output_sha256=digest(after.with_suffix(".output")),
                                  cores=[old["materializations"], new["materializations"]],
                                  events=[len(original), len(updated)],
                                  selections=len(selected))
    return results


if __name__ == "__main__":
    print(json.dumps(compare(*map(Path, sys.argv[1:])), indent=2))
