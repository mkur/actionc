"""Measure standalone pointer retention replay from the repository root."""
import csv
from hashlib import sha256
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "6502-zero-page-allocation"))
import study as cli

WORK = cli.WORK = Path("build/lateptr").resolve()


def profile(case, policy):
    out = cli.folder(policy, case)
    image = (out / "xex").read_bytes()
    checks, decisions, pending = [], [], []
    checkpoint = None
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        path = Path(tmp) / "trace"
        command = [cli.release(policy) / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *cli.args(case)[2:], "--trace-mir6502", path, "--trace-routine", "r0",
                   "--trace-max-bytes", str(512 << 20), "--emit-load"]
        result = sp.run(command, env=cli.ENV, check=True, capture_output=True)
        manifest = json.loads((path / "manifest.json").read_text())
        if manifest["status"] != "complete" or result.stdout != image:
            raise ValueError(f"{policy} {case}: incomplete trace or different XEX")
        with (path / "events.jsonl").open() as stream:
            for event in map(json.loads, stream):
                kind, data = event["kind"], event["data"]
                if kind == "selection":
                    decisions.append(data)
                elif kind == "pointer-trial-start":
                    if pending or checkpoint is not None:
                        raise ValueError("unexpected nested trial")
                    checkpoint = len(decisions), len(checks)
                elif kind == "pointer-trial-rollback":
                    position, first = checkpoint
                    del decisions[position:]
                    for entry in checks[first:]:
                        entry["outcome"] = "discarded"
                    checkpoint = None
                elif kind == "pointer-trial-commit":
                    checkpoint = None
                elif kind == "pointer-deferred":
                    pending.append([data["family"], "deferred"])
                elif kind == "preservation-family":
                    pending.append([data["family"], "reuse"])
                elif kind == "work" and "late_cleanup_preservation_replays" in data.values():
                    pending[-1][1] = "replay"
                elif kind in ("procedure-late", "late-cleanup-result", "pointer-retained-result"):
                    owner = data.get("family", "Cleanup")
                    outcome = data.get("outcome") or ("accepted" if data["accepted"] else "declined")
                    if kind == "pointer-retained-result":
                        owner = "Retained"
                    else:
                        decisions.append(dict(owner=owner, outcome=outcome))
                    checks.extend(dict(case=case, policy=policy, edit=owner, outcome=outcome,
                                       earlier=f, check=action) for f, action in pending)
                    pending.clear()
    replayed = [r for r in checks if r["check"] == "replay"]
    if checkpoint is not None or pending or len(replayed) != manifest["work"]["late_cleanup_preservation_replays"]:
        raise ValueError(f"{case}: unaccounted preservation checks")
    (out / "decisions.json").write_text(json.dumps(decisions, sort_keys=True, indent=2))
    digest = sha256(json.dumps(decisions, sort_keys=True).encode()).hexdigest()
    info = dict(case=case, policy=policy, xex=len(image), sha256=sha256(image).hexdigest(),
                decisions=digest, checks=len(checks), replays=len(replayed),
                pointer=sum(r["earlier"] == "PointerRetention" for r in replayed))
    return info, checks, manifest["work"]


def baseline(policy):
    rows, checks = [], []
    with (HERE.parent / "6502-captured-comparison-batching/work.csv").open(newline="") as stream:
        hashes = {r["case"]: r["sha256"] for r in csv.DictReader(stream) if r["policy"] == "batch"}
    for case, expected in zip(cli.CASES, [(5, 18), (2, 10)]):
        cli.run(case, policy, warm=True)
        info, events, _ = profile(case, policy)
        if info["sha256"] != hashes[case] or (info["pointer"], info["replays"]) != expected:
            raise ValueError(info)
        rows.append(info)
        checks.extend(events)
        print(info, flush=True)
    cli.save("baseline.csv", rows)
    cli.save("control-checks.csv", checks)


if __name__ == "__main__":
    baseline(sys.argv[1] if len(sys.argv) > 1 else "immediate")
