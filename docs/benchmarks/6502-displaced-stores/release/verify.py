"""Reconcile each production image with the control's fixups and the audit."""

import csv
import json
import re
import sys
from collections import Counter
from hashlib import sha256
from pathlib import Path

from controls import controls
from linked import qr, real, sieve, step_window
from path import test as path_test

audit = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(audit.parent / "6502-loop-ends-and-offsets"))
from inventory import Edit, moved, save, work
from trial import link, ops, project

ops.update({0xAD: ("LDA.A", 2), 0x29: ("AND", 1)})


class Image:
    def __init__(self, case):
        self.case = case
        raw = json.loads((work / "images" / f"{case}.json").read_bytes())
        self.origin = raw["origin"]
        self.code = bytes(raw["bytes"])
        self.xex = (work / "controls" / f"{case}.xex").read_bytes()
        assert self.code == self.xex[6:-6]
        self.fix = {a: (t, d, k) for a, w, t, d, k in raw["fixups"]}
        assert project(self, (), self.origin) == self.xex


def edits(im, row):
    if not row:
        return ()
    start = int(row["pc"], 16) - im.origin
    end = start + int(row["before"])
    if row["mode"] == "mask":
        seq = ((0xA8, None), (0xAD, start + 11), (0x29, start + 14), (0x91, end - 2))
    else:
        n = 2 if row["mode"] == "count_both" else 0
        seq = (
            (0xA4, start),
            (0xA6, start + 13),
            *((0xE8, None),) * n,
            (0xBD, end - 7),
            (0x91, end - 2),
        )
    return (Edit(start, end, row["mode"], int(row["saved"]), seq),)


# The existing loop layout pass changes one sieve loop after QR_1D in
# each full suite. Use the original test, body and JMP from the control.
# All locations refer to the unmodified control, before store shrinkage.
rotations = {"full-cart": (0x2FE5, 11, 36), "full-standalone": (0x30DC, 21, 48)}


def position(im, changes, offset, *, destination=False):
    if im.case in rotations:
        pc, body, jump = rotations[im.case]
        a = pc - im.origin
        x = offset - a
        # Edges to the old latch now go straight to the guard.
        if destination and x == jump:
            offset = a
            x = 0
        if 0 <= x < body:
            offset += 3 + jump - body
        elif body <= x < jump:
            offset += 3 - body
        elif jump <= x < jump + 3:
            offset -= jump
    return moved(offset, changes)


def layout(im, changes, origin, projected):
    if im.case not in rotations:
        return projected
    pc, body, jump = rotations[im.case]
    a = pc - im.origin
    assert im.code[a + jump] == 0x4C and im.fix[a + jump + 1] == (a, 0, "Word16")
    data = bytearray(projected)
    start = moved(a, changes) + 6
    end = start + jump + 3
    data[start:end] = (
        data[end - 3 : end] + data[start + body : end - 3] + data[start : start + body]
    )
    for src, (target, add, kind) in im.fix.items():
        if not (a <= src < a + jump + 3 or a <= target < a + jump + 3):
            continue
        dest = position(im, changes, src)
        val = link.encode(
            kind, position(im, changes, target, destination=True) + add, dest, origin
        )
        data[6 + dest : 6 + dest + len(val)] = val
    return bytes(data)


def page_costs(im, changes):
    # A taken relative branch costs one more cycle across a page. Report
    # static sites only. Both origins have identical page offsets.
    counts = []
    for move, target_pos in [
        (lambda x: x, lambda x: x),
        (lambda x: moved(x, changes), lambda x: moved(x, changes)),
        (
            lambda x: position(im, changes, x),
            lambda x: position(im, changes, x, destination=True),
        ),
    ]:
        counts.append(
            sum(
                (im.origin + move(src) + 1) // 256
                != (im.origin + target_pos(target) + add) // 256
                for src, (target, add, kind) in im.fix.items()
                if kind == "Relative8"
            )
        )
    return [im.case, *counts]


def relocated_map(im, changes, text):
    def address(m):
        pos = int(m[1], 16) - im.origin
        if not 0 <= pos < len(im.code):
            return m[0]
        return f"${position(im, changes, pos) + im.origin:04X}"

    return re.sub(r"\$([0-9A-F]{4})\b", address, text)


def verify(im, row, after, data, cpu, loops):
    changes = edits(im, row)
    old = work / "controls" / im.case
    expected_map = relocated_map(im, changes, old.with_suffix(".map").read_text())
    assert after.with_suffix(".map").read_text() == expected_map, im.case
    text = after.with_suffix(".asm").read_text()
    for delta in (0x200, 0):
        origin = im.origin + delta
        other = text.replace(
            f"ACTIONC_ORIGIN = ${im.origin:04X}", f"ACTIONC_ORIGIN = ${origin:04X}"
        )
        assert not delta or text != other
        stem = work / "linked" / im.case
        xex, labels = link.assemble(stem, other, "\n")
        assert (xex, labels) == link.assemble(stem, other, "\r\n")
        projected = project(im, changes, origin)
        assert xex == layout(im, changes, origin, projected), (im.case, delta)
        if not delta:
            assert xex == data
        if not row:
            continue
        key = "shifted_sha256" if delta else "native_sha256"
        assert sha256(projected).hexdigest() == row[key], (im.case, key)
        (e,) = changes
        ram = bytearray(65536)
        ram[origin : origin + len(xex) - 12] = xex[6:-6]
        if e.form == "mask":
            real(ram, labels)
        elif e.form == "both":
            qr(ram, labels)
        control = project(im, (), origin)[6:-6]
        if im.case in rotations:
            pc, body, _ = rotations[im.case]
            begin = pc - im.origin
            end = im.fix[begin + body - 2][0]
            cart = im.case.endswith("-cart")
            for index in (0x1900, 0x1FEF, 0x1FFF, 0x2000):
                old_state, c1 = sieve(
                    control, origin, origin + begin, origin + end, cart, index
                )
                new_state, c2 = sieve(
                    xex[6:-6],
                    origin,
                    origin + moved(begin, changes),
                    origin + moved(end, changes),
                    cart,
                    index,
                )
                assert old_state == new_state
                loops.append(
                    [im.case, delta, index, len(range(index, 8192, 17)), c1, c2]
                )
        for change in range(1 if e.form == "mask" else 2):
            cycles = Counter()
            for dest in (0x7100, 0x71FD, 0x70FF):
                for v in range(256):
                    a = step_window(control, origin, e, False, v, dest, change)
                    b = step_window(xex[6:-6], origin, e, True, v, dest, change)
                    cycles[a - b] += 1
            assert set(cycles) == {16 if e.form == "mask" else 18}
            cpu.extend([im.case, delta, change, c, n] for c, n in cycles.items())
        if not delta and im.case.startswith("tn"):
            link.run_tn(stem, text, labels, im, "production", e.saved)


def main():
    before = controls(work / "controls")
    with (audit / "trials.csv").open(newline="") as stream:
        trials = {
            r["case"]: r
            for r in csv.DictReader(stream)
            if r["mode"] in ("mask", "count_both", "both")
            and (not r["case"].startswith("tn") or r["source"] == "count")
        }
    assert len(trials) == 10
    (work / "linked").mkdir(exist_ok=True)
    link.timings = []
    production, cpu, counts, paths = [], [], [], []
    keys = [
        "rewrite_analysis_builds",
        "materializations",
        "parameter_home_trials",
        "cross_call_home_trials",
        "outline_trials",
        "loop_layout_trials",
        "branch_sharing_trials",
        "emission_invocations",
        "inner_emission_probes",
        "pipeline_attempts",
        "indirect_store_candidates",
        "indirect_store_trial_scalar",
        "indirect_store_trial_indexed",
    ]
    pages, loops = [], []
    for case in sorted(before):
        im = Image(case)
        row = trials.get(case)
        final = work / "final-images" / case
        data = final.with_suffix(".xex").read_bytes()
        saved = len(im.xex) - len(data)
        assert saved == (int(row["saved"]) if row else 0), (case, saved)
        assert saved or data == im.xex
        verify(im, row, final, data, cpu, loops)
        if row:
            pages.append(page_costs(im, edits(im, row)))
        for folder in ("controls", "final-images"):
            trace = json.loads((work / folder / case / "manifest.json").read_bytes())
            assert trace["output_sizes"]["load_file_bytes"] == len(
                (work / folder / f"{case}.xex").read_bytes()
            )
            stats = trace["work"]
            reasons = {k for k in stats if k.startswith("indirect_store_")} - set(keys)
            assert not reasons, (case, reasons)
            counts.append([case, folder, *[stats.get(k, 0) for k in keys]])
            if case.startswith("tn"):
                results = list(path_test(case, folder))
                assert len(results) == 8
                assert {r[8] for r in results} == {
                    1316 if folder == "controls" else 1172
                }
                paths.extend(results)
        production.append(
            [
                case,
                len(im.xex),
                len(data),
                saved,
                row["mode"] if row else "",
                sha256(data).hexdigest(),
            ]
        )
        print(case, saved, flush=True)
    save("production.csv", "case control final saved trial sha256", production)
    save("work.csv", "case compiler " + " ".join(keys), counts)
    save("sieve.csv", "case shift start iterations control production", loops)
    save("pages.csv", "case control projected production", pages)
    save("cpu.csv", "case shift changed_index cycles_saved pairs", cpu)
    save(
        "path.csv",
        "case compiler panel depth slot next_slot adjacent guard cycles i j",
        paths,
    )
    save(
        "workloads.csv",
        "case mode arena panel64 peak_stack swap copy256 copy512",
        link.timings,
    )
    print(sum(r[-1] for r in cpu), "paired store executions")


if __name__ == "__main__":
    main()
