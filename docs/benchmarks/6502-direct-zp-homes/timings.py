"""Extract the three verified VM runs, including their wrap and branch controls."""
import csv
from pathlib import Path
import re
import sys


def parse(text):
    text = text.replace("\r\n", "\n")
    assert re.findall(r"test result: ok\. (\d+) passed; 0 failed", text) == ["1", "4"]
    results = {}
    chunks = re.split(r"(TN(?:DBG)?)\.ACT (ActionCart|Standalone) (\d+) bytes", text)
    assert len(chunks) == 17
    for i in range(1, len(chunks), 4):
        source, runtime, _, part = chunks[i:i+4]
        case = source.lower() + ("-cart" if runtime == "ActionCart" else "-standalone")
        penalties, = re.findall(r"TN page penalties (\d+) entries \[0, 0, 0, 0, 0\]", part)
        init, = re.findall(r"InitPanels 64 files (\d+) cycles", part)
        peak, = re.findall(r"peak stack (\d+) bytes", part)
        swap, other = re.findall(r"SwapWin (\d+)", part)
        small, large = re.findall(r"Copy (\d+)", part)
        assert swap == other
        for field, value in zip(("init_64", "branch_penalties", "stack_bytes", "swap", "copy_256", "copy_512"),
                                (init, penalties, peak, swap, small, large), strict=True):
            results[case, field] = int(value)
    for rt, runtime in (("cart", "ActionCart"), ("standalone", "Standalone")):
        for case, routine, labels in [
            ("boing", "ATARI.REAL.TruncateForFloor", ("3F", "BF", "40", "C1", "44")),
            ("robot", "MACHINE.Compose", ("compose",)),
            ("robot", "MACHINE.Label", ("label",)),
            ("allocate", "Alloc", ("exact", "split", "boundary")),
        ]:
            name = case + "-" + rt
            values = re.findall(re.escape(name + " " + routine) + r" (\d+)", text)
            for label, value in zip(labels, values, strict=True):
                results[name, label] = int(value)
        values = re.findall(r"Range " + runtime + r" \d+ \d+ (\d+)", text)
        for label, value in zip(("plus", "minus", "lower_retry", "upper_retry"), values, strict=True):
            results["tn-" + rt, label] = int(value)
    return results


work = Path(sys.argv[1])
modes = ["base", "block", "edge"]
runs = []
for mode in modes:
    log = (work / f"check-{mode}.log").read_text().replace("\r\n", "\n")
    run = parse(log)
    assert parse(log.replace("\n", "\r\n")) == run
    runs.append(run)
assert runs[0].keys() == runs[1].keys() == runs[2].keys()
with (work / "timings.csv").open("w", newline="") as stream:
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow(["case", "measurement", *modes, "base_minus_edge"])
    for key in sorted(runs[0]):
        values = [r[key] for r in runs]
        writer.writerow([*key, *values, values[0] - values[-1]])
