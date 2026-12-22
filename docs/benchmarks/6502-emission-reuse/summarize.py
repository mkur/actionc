"""Join the untimed structural census to per-request timings and validate the controls."""
import csv
import json
from pathlib import Path
from statistics import median
import sys

from run import CASES, MODES, ORDERS


def shape(row):
    # Timed runs don't intern MIR. Compare all remaining request metadata.
    kind = row[0]
    if kind == "verify":
        return (*row[:4], row[5])
    if kind == "emit":
        return (kind, row[1], len(row[2]), row[3], row[5])
    return tuple(row[:2])


def classify(events):
    # A key ends in the program ID so we can retain only the result of a selector.
    seen, previous, carried = set(), set(), set()
    stage = 0
    family = source = ""
    for index, row in enumerate(events):
        kind = row[0]
        if kind == "reset":
            assert not family
            stage += 1
            previous, carried, source, changed = set(), set(), "", ""
            continue
        if kind == "enter":
            assert not family
            _, family, initial = row
            previous = {k for k in previous if k[-1] == initial}
            carried = {k for k in carried if k[-1] == initial}
            local = set()
            continue
        if kind == "leave":
            assert family == row[1]
            previous = {k for k in local if k[-1] == row[2]}
            carried = previous | (carried if initial == row[2] else set())
            changed = int(initial != row[2])
            source, family = family, ""
            continue

        _, flag, detail, origin, program, site, *_ = row
        if kind == "verify":
            label = "pre" if flag == "PreEmission" and detail else "other"
            key = (kind, flag, detail, origin, program)
        else:
            assert kind == "emit"
            label = "physical" if flag else "plain"
            key = (kind, flag, tuple(detail), origin, program)

        def match(k):
            if family and label != "other":
                if k in local:
                    return "local"
                if k in previous:
                    return "prior"
                if k in carried:
                    return "forward"
            return "repeat" if k in seen else "first"

        layout = ("layout", origin, program)
        yield dict(event=index, stage=stage, selector=family, previous=source if family else "",
                   previous_changed=changed if family else "",
                   request=label, program=program, origin=origin,
                   phase=flag if kind == "verify" else "",
                   bound=int(detail) if kind == "verify" else "",
                   references=" ".join(map(str, detail)) if kind == "emit" else "",
                   site=site.removeprefix("src/mir6502/"), reuse=match(key),
                   layout=match(layout) if kind == "emit" else "")
        keys = {key, layout} if kind == "emit" else {key}
        seen.update(keys)
        if family and label != "other":
            local.update(keys)
    assert not family


def requests(out, case, timed):
    def read(mode, run=0):
        return json.loads((out / f"{case}-{mode}-{run}.json").read_text())

    census = read("census")
    rows = list(classify(census["rows"]))
    print(case, "programs", census["programs"], "borrowed", census["borrowed"])
    expected = [shape(row) for row in census["rows"]]
    for run in range(1 + len(ORDERS) if timed else 1):
        profile = read("profile", run)
        assert [shape(row) for row in profile["rows"]] == expected
        assert profile["borrowed"] == census["borrowed"]
        variants = ("verify", "images", "layout")
        for mode in variants if run else (*variants, "check"):
            actual = read(mode, run)
            assert actual["borrowed"] == census["borrowed"]
            for scope in ("local", "prior"):
                counts = [sum(r["reuse"] == scope and r["request"] == k for r in rows)
                          for k in ("pre", "plain", "physical")]
                if mode not in ("images", "check"):
                    counts[1:] = [0, 0]
                layouts = sum(r["layout"] == scope for r in rows)
                counts.append(layouts if mode in ("layout", "check") else 0)
                assert actual[scope] == counts, (case, mode, run, scope, counts, actual)
        if run:
            for r in rows:
                event = profile["rows"][r["event"]]
                r[f"ns{run}"] = event[6]
                r[f"layout_ns{run}"] = event[7] if event[0] == "emit" else 0
    return rows


def ms(rows, timer="ns"):
    totals = [sum(int(r[f"{timer}{run}"]) for r in rows) for run in range(1, 1 + len(ORDERS))]
    return round(median(totals) / 1e6, 2)


def stats(label, rows, scope="reuse", timer="ns"):
    def cell(subset):
        return f"{len(subset)}/{ms(subset, timer)}"
    print(label, cell(rows), *(cell([r for r in rows if r[scope] == match])
                               for match in ("first", "local", "prior", "forward", "repeat")),
          cell([r for r in rows if r[scope] != "first"]))


def report(case, rows, times):
    print(case, "counts/ms  all  first  local  prior  forward  other-repeat  all-repeats")
    for kind in ("pre", "other", "plain", "physical"):
        stats(kind, [r for r in rows if r["request"] == kind])
    stats("total", rows)
    images = [r for r in rows if r["layout"]]
    stats("images", images)
    stats("layout", images, "layout", "layout_ns")
    extra = [r for r in images if r["reuse"] == "first" and r["layout"] != "first"]
    stats("layout on distinct emissions", extra, "layout", "layout_ns")
    for subset in (rows, images):
        eligible = [r for r in subset if r["reuse"] in ("prior", "local")]
        print("eligible", len(eligible), ms(eligible), "ms, including layout",
              ms(eligible, "layout_ns"), "ms")
    for changed in (0, 1):
        pre = [r for r in rows if r["reuse"] == "prior" and r["request"] == "pre"
               and str(r["previous_changed"]) == str(changed)]
        print("previous changed", changed, "checks", len(pre), ms(pre), "ms")
    stats("cost", [r for r in images if "address_values.rs" in r["site"]])
    stats("image size", [r for r in images if "pre_emission.rs" in r["site"]])
    plans = [r for r in images if r["layout"] in ("prior", "local")]
    print("eligible layouts", len(plans), ms(plans, "layout_ns"), "ms")
    for requests_in_scope in (images, [r for r in images if r["request"] == "plain"]):
        hits = [r for r in requests_in_scope if r["reuse"] in ("prior", "local")]
        assert all(r["layout"] in ("prior", "local") for r in hits)
        remainder = [sum(int(r[f"ns{i}"]) - int(r[f"layout_ns{i}"]) for r in hits)
                     for i in range(1, 1 + len(ORDERS))]
        print(len(hits), "image hits after layout", round(median(remainder) / 1e6, 2), "ms")
    wall = {}
    for mode in MODES:
        sample = [r for r in times if (r["case"], r["mode"]) == (case, mode)]
        assert len(sample) == len(ORDERS)
        wall[mode] = median(float(r["wall_s"]) for r in sample)
        cpu = median(float(r["cpu_s"]) for r in sample)
        print(mode, round(wall[mode], 4), round(cpu, 4), "s, change from release",
              round(100 * (wall[mode] / wall["release"] - 1), 2), "%")


def main(out, saved):
    if not __debug__:
        raise ValueError("use Python with assertions enabled")
    times = []
    if (out / "timing.csv").exists():
        with (out / "timing.csv").open() as f:
            times = list(csv.DictReader(f))
    for case in CASES:
        if saved:
            with (out / f"{case}.csv").open() as f:
                report(case, list(csv.DictReader(f)), times)
            continue
        rows = requests(out, case, bool(times))
        if not times:
            for kind in ("pre", "other", "plain", "physical"):
                group = [r for r in rows if r["request"] == kind]
                print(kind, len(group), {k: sum(r["reuse"] == k for r in group)
                                         for k in ("first", "local", "prior")})
            continue
        with (out / f"{case}.csv").open("w") as f:
            writer = csv.DictWriter(f, fieldnames=rows[0], lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
        report(case, rows, times)


if __name__ == "__main__":
    saved = len(sys.argv) == 1
    main(Path(__file__).parent if saved else Path(sys.argv[1]), saved)
