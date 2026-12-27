"""Re-emit separately with tracing. Keep only the selected final layout and work counters."""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

from matrix import GOALS, cases


def extract(trace):
    manifest = json.loads((trace / "manifest.json").read_text())
    assert manifest["status"] == "complete" and manifest["first_omitted_stage"] is None
    snapshot = manifest["final_snapshot"]
    layout = manifest["final_layout"]
    assert snapshot and layout and layout > snapshot
    result = {k: manifest["work"][k] for k in ("materializations", "emission_invocations")}
    result["homes"] = []
    with (trace / "events.jsonl").open("rb") as stream:
        for line in stream:
            if not line.endswith((b'"snapshot"}\n', b'"final-layout"}\n', b'"final-home"}\n')):
                continue
            if (b'"final-home"' not in line[-24:]
                    and not any(f'"id":{n},'.encode() in line[-60:] for n in (snapshot, layout))):
                continue
            event = json.loads(line)
            data = event["data"]
            if event["id"] == snapshot:
                assert data["scope"] == "program"
                result["frames"] = data["frames"]
                result["routines"] = [{k: v for k, v in r.items() if k != "blocks"}
                                      for r in data["routines"]]
                result["globals"] = [s for s in (trace / data["mir_file"]).read_text().splitlines()
                                     if s.startswith(("global ", "static "))]
            elif event["id"] == layout:
                assert data["snapshot"] == snapshot
                result["symbols"] = data["storage_symbols"]
            elif event["id"] > layout and data["snapshot"] == snapshot:
                result["homes"].append(data)
    assert "frames" in result and "symbols" in result
    return result


def collect(job):
    work, row, goal = job
    case = row["case"]
    dest = work / goal / (case + ".json")
    args = shlex.split(row[goal])
    with tempfile.TemporaryDirectory(dir=work) as directory:
        trace = Path(directory) / "trace"
        command = ["target/release/actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *args[2:args.index("--listing")], "--emit-load", "--trace-mir6502", str(trace),
                   "--trace-max-bytes", "536870912", row["source"]]
        output = subprocess.check_output(command, stderr=subprocess.PIPE)
        assert output == dest.with_suffix(".xex").read_bytes(), dest
        stats = extract(trace)
        dest.write_text(json.dumps(stats))
        print(goal, case, len(stats["homes"]), flush=True)


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    jobs = [(work, row, goal) for row in cases(work) for goal in GOALS]
    jobs.sort(key=lambda j: (work / j[2] / (j[1]["case"] + ".xex")).stat().st_size, reverse=True)
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(collect, jobs))
