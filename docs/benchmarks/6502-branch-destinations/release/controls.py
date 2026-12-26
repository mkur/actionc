"""Compare the default and explicit non-size goals with the unmodified compiler."""
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import matrix, options, work

rows = [r for r in matrix if r["case"].startswith(("tn-", "lander-"))]
for row in rows:
    outputs = {}
    for goal in ("default", "O2", "O3"):
        flags = options(row, goal)
        if goal == "default":
            flags.remove("-default")
        for compiler in sys.argv[2:]:
            path = work / "control-test.xex"
            subprocess.run([compiler, "--mode", "mir6502", *flags, "-o", path, row["source"]],
                           check=True, stderr=subprocess.PIPE)
            data = path.read_bytes()
            assert outputs.setdefault(goal, data) == data, (row["case"], goal)
    assert outputs["default"] == outputs["O2"]
    print(row["case"], "default, -O2 and -O3 unchanged", flush=True)
