"""Summarize an untimed probe run. Keep candidate and policy boundaries."""
from collections import Counter, defaultdict
from pathlib import Path
import json
import sys


def counts(filename):
    profile = json.loads(Path(filename).read_text())
    totals = Counter()
    families = defaultdict(Counter)
    for key, _, path in profile["calls"]:
        key = key.split("@")[0]
        if key.startswith("emit/"):
            totals["emissions"] += 1
            continue
        if key in {"verification_reuse", "rewrite_reuse"}:
            kind = key
        elif key.startswith("verify/"):
            kind = "pre_emission" if "/PreEmission/" in key else "other_checks"
        elif key == "analysis/false/false/None":
            kind = "rewrite"
        elif key.startswith("analysis/false/true/Some"):
            kind = "source_homes"
        else:
            raise ValueError(key)
        totals[kind] += 1
        parts = path.split(">")
        scope = next((p[7:] for p in parts if p.startswith("family_")), None)
        if "late-private-store-cleanup" in parts:
            scope = "Cleanup"
        if "preservation-replay" in parts:
            scope = "Preservation"
        if "pruning" in parts:
            scope = "Pruning"
        if "scratch-reads" in parts:
            scope = "ScratchReads"
        if scope is None and ("finish_emission_preparation" in parts or "finalize_output" in parts):
            scope = "Final"
        if scope:
            owner = "resumed" if "resume_output" in parts else "initial"
            families[owner + "/" + scope][kind] += 1
    work = Counter(profile["counters"])
    if not totals["emissions"]:
        raise ValueError("use TN_COMPARE_INPUTS=1 for the untimed census")
    if work["local_verification_requests"] != work["local_full_checks"] + work["verification_reuses"]:
        raise ValueError("unbalanced verification requests")
    if work["local_rewrite_requests"] != work["local_rewrite_builds"] + work["rewrite_reuses"]:
        raise ValueError("unbalanced rewrite requests")
    return dict(totals=totals, families=families, counters=work)


if __name__ == "__main__":
    print(json.dumps(counts(sys.argv[1]), indent=2, sort_keys=True))
