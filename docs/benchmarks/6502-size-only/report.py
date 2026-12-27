"""Reconcile accepted selector events, linked stage sizes and independent switches."""

import csv
import sys
from collections import Counter
from hashlib import sha256
from pathlib import Path

work = Path(sys.argv[1]).resolve()


def write(name, header, rows):
    with (work / name).open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(header.split())
        writer.writerows(rows)


def xex(mode, goal, case):
    return (work / mode / goal / (case + ".xex")).read_bytes()


def events(mode, goal, case):
    data = (work / mode / goal / (case + ".log")).read_text()
    return [s.split()[1:] for s in data.splitlines() if s.startswith("audit ")]


def rotations(mode, goal, case):
    return {(r, b) for k, *d in events(mode, goal, case) if k == "rotation" for r, b in [d]}


def fmt(pairs):
    return " ".join(f"{r}/{b}" for r, b in sorted(pairs))


def stage(log, key):
    [n] = [int(d[0]) for k, *d in log if k == key]
    return n + 12  # Atari XEX headers and RUNAD


def crosses(pc, dest):
    return int((pc + 2) // 256 != dest // 256)


def branches(log, mode, goal, case):
    for k, *d in log:
        if k != "branch":
            continue
        kind, r, b, *addrs = d
        pc, skip, actual, target = map(int, addrs)
        charge = crosses(actual, target)
        if kind == "Carry":
            before, fall, redirect = 0, "", charge
        elif kind == "Second":
            before = crosses(pc, skip)
            fall, redirect = 0, charge - before
        else:
            assert kind in ("Single", "First")
            before = crosses(pc, skip)
            fall, redirect = -1 - before, 1 + charge
        yield [
            mode,
            goal,
            case,
            kind,
            r,
            b,
            *[f"{int(a):04X}" for a in addrs],
            before,
            charge,
            fall,
            redirect,
        ]


if __name__ == "__main__":
    assert __debug__
    images, sites, outlines, trials = [], [], [], []
    cases = sorted(p.stem for p in (work / "stock/Os").glob("*.xex"))
    assert len(cases) == 62
    for case in cases:
        os, o2, o3 = [xex("base", g, case) for g in ("Os", "O2", "O3")]
        for g in ("Os", "O2", "O3"):
            assert xex("base", g, case) == xex("stock", g, case)
            assert all(k != "inline" for k, *_ in events("base", g, case))
        assert xex("strict-inline", "Os", case) == os
        assert xex("plain", "Os", case) == o2
        assert len(o2) == len(o3)
        log = events("base", "Os", case)
        early, middle, late = [stage(log, k) for k in ("early", "middle", "late")]
        assert late == len(os) and stage(events("no-compare", "Os", case), "early") == len(o2)
        bs = list(branches(log, "base", "Os", case))
        sites.extend(bs)
        n = Counter(row[3] for row in bs)
        sharing = 3 * (len(bs) - n["Carry"])
        assert middle - late == sharing + n["Carry"]
        totals = {}
        for k, *d in log:
            if k == "outline":
                kind, count, saving = d
                c = totals.setdefault(kind, Counter())
                c["groups"] += 1
                c["sites"] += int(count)
                c["redirects"] += int(count) - int(kind in ("Return", "Jump"))
                c["estimate"] += int(saving)
        for k, c in sorted(totals.items()):
            outlines.append([case, k, c["groups"], c["sites"], c["redirects"], c["estimate"]])
        marginal = [
            len(xex(m, "Os", case)) - len(os)
            for m in ("no-compare", "no-outline", "no-share", "no-carry")
        ]
        images.append(
            [
                case,
                len(o2),
                len(o3),
                len(os),
                len(o2) - len(os),
                len(o2) - early,
                early - middle,
                sharing,
                n["Carry"],
                *marginal,
                *[sha256(a).hexdigest() for a in (o2, o3, os)],
            ]
        )
        for g in ("O2", "O3"):
            for mode in ("compare", "same-page", "second"):
                trial = xex(mode, g, case)
                control = "base" if mode == "compare" else "compare"
                old = xex(control, g, case)
                diff = len(old) - len(trial)
                if old == trial:
                    continue
                before = rotations(control, g, case)
                after = rotations(mode, g, case)
                transfers = list(branches(events(mode, g, case), mode, g, case))
                sites.extend(transfers)
                if mode == "compare":
                    assert diff == len(o2) - early and not transfers
                else:
                    assert diff == len(transfers) * (1 if mode == "same-page" else 3)
                trials.append(
                    [
                        g,
                        case,
                        mode,
                        control,
                        len(old),
                        len(trial),
                        diff,
                        fmt(before - after),
                        fmt(after - before),
                        sha256(trial).hexdigest(),
                    ]
                )
    write(
        "images.csv",
        "case O2 O3 Os gap compare outline sharing carry without_compare_delta without_outline_delta without_sharing_delta without_carry_delta O2_sha256 O3_sha256 Os_sha256",
        images,
    )
    write("outlines.csv", "case kind groups sites redirects estimated_saving", outlines)
    write(
        "branches.csv",
        "mode goal case kind routine block old_pc old_target pc target old_penalty penalty other_delta redirected_delta",
        sites,
    )
    write(
        "trials.csv",
        "goal case mode control before after saved lost_rotations gained_rotations sha256",
        trials,
    )
