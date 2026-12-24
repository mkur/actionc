"""Summarize practice.py --state runs and check every captured byte."""
import csv
import hashlib
from pathlib import Path
import re
import sys


def captures(path, actors):
    entries = {}
    for line in (path / "robot-standalone.asm").read_text().splitlines():
        match = re.match(r"; ===== PROC MACHINE\.(Compose|DrawRow) \$([0-9A-F]+)\.\.", line)
        if match:
            entries[match[1]] = int(match[2], 16)
    with (path / f"visits-{actors}.csv").open(newline="") as stream:
        counts = {int(pc): int(visits) for pc, visits, cycles in csv.reader(stream)}
    return [counts.get(entries[name], 0) for name in ("Compose", "DrawRow")]


def measurements(path, actors):
    for line in (path / "practice.log").read_text().splitlines():
        if line.startswith(f"actors={actors} "):
            data = dict(item.split("=") for item in line.split())
            return (int(data[key]) for key in ("play", "draw", "peak"))
    raise ValueError(f"No {actors} measurement in {path}")


def compare(before, after):
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["build", "enemies", "ticks", "play", "draw", "total", "peak",
                     "compose_visits", "drawrow_visits", "state_bytes", "state_sha256"])
    for actors, enemies in [("false", 0), ("true", 4)]:
        state = f"state-{actors}.bin"
        expected = (before / state).read_bytes()
        if len(expected) != 320576 or expected != (after / state).read_bytes():
            raise ValueError(f"Missing or changed VM state with {enemies} enemies")
        for build, path in [("before", before), ("after", after)]:
            play, draw, peak = measurements(path, actors)
            writer.writerow([build, enemies, 64, play, draw, play + draw, peak,
                             *captures(path, actors), len(expected),
                             hashlib.sha256(expected).hexdigest()])


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("Pass the before and after directories")
    compare(*(Path(p) / "mir6502" for p in sys.argv[1:]))
