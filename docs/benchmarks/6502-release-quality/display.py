"""Measure the shipped mixed Action!/assembly routines with the original demo checks."""
from contextlib import redirect_stdout
import io
from pathlib import Path
import re
import sys
from unittest.mock import patch

from matrix import BENCH, HERE, cases, read

sys.path.insert(0, str(BENCH / "6502-loop-counters"))
import measure_lms
import measure_masked


def frames(stem, pc, system, control):
    command = f"bpc {pc:04X}\n" + "cont\n" * 5100 + "quit\n"
    text = measure_masked.monitor_output(stem, system, command)
    samples = re.findall(r"A=(\w\w) X=\w\w Y=\w\w S=\w\w P=\S+ PC=" + f"{pc:04X}", text)
    assert len(samples) == 5100 and set(samples) == {"00", "01"}
    ready = [i for i, a in enumerate(samples) if a == "01"]
    # Find whole effects by the clear-screen gaps. The first size-mode PAL
    # effect has one more publication than the original fixed window.
    boundaries = [i + 1 for i, (a, b) in enumerate(zip(ready, ready[1:])) if b - a > 5]
    assert len(boundaries) >= 4
    duration = 1000 if system == "pal" else 1200
    start, gaps, spans = 0, [], []
    for stop in boundaries[:4]:
        span = ready[stop - 1] - ready[start] + 1
        assert abs(span - duration) <= 1
        spans.append(span)
        active = ready[start:stop - 1]  # Omit each effect's final black publication.
        gaps.extend(b - a for a, b in zip(active, active[1:]))
        start = stop
    if control:
        original = io.StringIO()
        with patch.object(measure_masked, "monitor_output", return_value=text), redirect_stdout(original):
            measure_masked.frames(stem, pc, system)
        assert f"one {gaps.count(1)} two 0 longer []" in original.getvalue()
    assert gaps and set(gaps) == {1}, (stem, system, spans, gaps.count(1))
    print(system, "spans", spans, "active single-tick intervals", len(gaps), flush=True)


def main(work):
    cases(work)
    images = {(r["case"], r["goal"]): r["sha256"] for r in read(HERE / "images.csv")}
    for name in ("bobs-standalone", "plasma-cart"):
        seen = set()
        for goal in ("O2", "Os", "O3"):
            digest = images[name, goal]
            if digest in seen:
                continue
            seen.add(digest)
            stem = str(work / goal / name)
            if name == "bobs-standalone":
                actual, pc = measure_masked.measure(stem, assembly=True)
                if goal == "O2":
                    control = actual
                assert control == actual
                for system in ("pal", "ntsc"):
                    frames(stem, pc, system, goal == "O2")
            else:
                measure_lms.measure(stem, assembly=True)
                for system in ("pal", "ntsc"):
                    assert measure_lms.frames(stem, system) == {1: 1024}


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
