"""Measure non-overlapping procedure ranges in the qualified assembly listings."""
import re
import subprocess as sp

from qualify_callees import old


def ranges(name, case):
    dest = old.ROOT / name
    out = dest / "O2" / case
    listing = out / "ranges.asm"
    image = out / "ranges.xex"
    sp.run([dest / "actionc", *old.options(case, "O2"), "--listing", listing, "-o", image],
           env=old.ENV, check=True, capture_output=True)
    data = image.read_bytes()
    assert data == (out / "xex").read_bytes()
    sizes = {}
    last = 0
    helpers = []
    for line in listing.read_text().splitlines():
        if line.startswith("; Runtime binding:"):
            helpers.append(line.split()[3])
        header = re.fullmatch(r"; ===== PROC (.+) \$([0-9A-F]+)\.\.\$([0-9A-F]+) =====", line)
        if header:
            label, start, end = header.groups()
            assert label not in sizes and last <= int(start, 16) <= int(end, 16)
            last = int(end, 16)
            sizes[label] = last - int(start, 16)
    assert sizes and helpers
    sizes["outside procedures"] = len(data) - sum(sizes.values())
    print(case, name, len(data), len(sizes) - 1, sizes["outside procedures"], helpers, flush=True)
    return sizes


def practice():
    # The practice VM charges every cycle to the executing procedure.
    rows = []
    profiles = {}
    for name in ("base", "order", "candidate"):
        log = old.ROOT / name / "O2/robot-standalone/vm.log"
        counts = {}
        for line in log.read_text().splitlines():
            if line.startswith("mr-robot,"):
                _, actors, label, size, cycles = line.split(",")
                counts[actors, label] = int(cycles)
        assert counts
        profiles[name] = counts
    for actors, label in sorted(set().union(*profiles.values())):
        counts = {name: data.get((actors, label), 0) for name, data in profiles.items()}
        if len(set(counts.values())) != 1:
            rows.append(dict(enemies=4 if actors == "true" else 0, routine=label, **counts))
    old.save("practice", rows)


if __name__ == "__main__":
    rows = []
    for case in old.CASES:
        results = {name: ranges(name, case) for name in ("base", "order", "candidate")}
        for label in sorted(set().union(*results.values())):
            sizes = {name: data.get(label, 0) for name, data in results.items()}
            if len(set(sizes.values())) != 1:
                rows.append(dict(case=case, section=label, **sizes))
    old.save("ranges", rows)
    practice()
