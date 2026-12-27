"""Inventory linked relative branches and screen independent, fixed-order layout trials."""

import json
import re
import sys
from collections import Counter, defaultdict
from hashlib import sha256

from measure import procedures, work

sys.path.insert(0, "docs/benchmarks/6502-branch-destinations")
from link import assemble, encode, save

__all__ = ["Image", "assemble", "encode", "save", "work"]


def crosses(pc, target):
    return (pc + 2) // 256 != target // 256


def reach(blocks, root, stop=None):
    seen = set()
    todo = [root]
    while todo:
        key = todo.pop()
        if key not in seen and key != stop:
            seen.add(key)
            todo.extend(blocks[key]["targets"])
    return seen


class Image:
    def __init__(self, path):
        self.case = path.stem
        s = work / "images" / self.case
        self.xex = s.with_suffix(".xex").read_bytes()
        self.text = s.with_suffix(".asm").read_text().replace("\r\n", "\n")
        d = json.loads(path.read_text())
        self.base = base = d["origin"]
        assert bytes(d["bytes"]) == self.xex[6:-6]
        assert self.xex == path.with_suffix(".xex").read_bytes()
        self.procs = procedures(self.text)
        self.end = base + len(self.xex) - 12
        self.fix = [(base + a, base + t, add, kind) for a, _, t, add, kind in d["fixups"]]
        self.rel = {}
        for src, t, add, kind in self.fix:
            encoded = encode(kind, t + add, src, 0)
            assert encoded == self.xex[src - base + 6 : src - base + 6 + len(encoded)]
            if kind == "Relative8":
                assert add == 0
                self.rel[src - 1] = t
        self.branch = dict(self.rel)
        # Machine blocks and local skips can have fixed displacements.
        self.ends = {}
        for pc, raw in re.findall(
            r"^        [A-Z][A-Z][A-Z]\S* .*?; \$([A-F0-9]{4}): ([A-F0-9 ]+)",
            self.text,
            re.MULTILINE,
        ):
            pc, raw = int(pc, 16), bytes.fromhex(raw)
            assert raw == self.xex[pc - base + 6 : pc - base + 6 + len(raw)]
            self.ends[pc + len(raw)] = raw[0]
            if raw[0] & 31 == 16 and len(raw) == 2:
                target = pc + 2 + int.from_bytes(raw[1:], "little", signed=True)
                assert self.branch.setdefault(pc, target) == target
        self.old = {p for p, t in self.branch.items() if crosses(p, t)}
        self.owner = {
            p: i for i, (a, b, _) in enumerate(self.procs) for p in self.branch if a <= p < b
        }
        self.blocked = set()
        self.classes = {}
        self.gaps = set()
        by_routine = defaultdict(dict)
        for block in d["blocks"]:
            by_routine[block["r"]][block["block"]] = block
        for blocks in by_routine.values():
            root = next(iter(blocks))
            live = reach(blocks, root)
            for key, b in blocks.items():
                lo, hi = base + b["start"], base + b["end"]
                term = base + b["term"] if b["term"] is not None else hi
                if b["asm"]:
                    self.blocked.update(
                        i for i, (a, z, _) in enumerate(self.procs) if a < hi and lo < z
                    )
                if b["kind"] == "jump" and term + 3 == hi and self.ends.get(hi) == 0x4C:
                    self.gaps.add(hi)
                for pc, target in self.rel.items():
                    if b["asm"] or b["kind"] != "branch" or not term <= pc < hi:
                        continue
                    self.classes[pc] = "MIR edge"
                    for h in b["targets"]:
                        if base + blocks[h]["start"] != target or key not in live:
                            continue
                        # A rotated header branches to the body, which does
                        # not dominate it. Check the return path as well.
                        if key not in reach(blocks, root, h):
                            self.classes[pc] = "latch"
                        elif h not in reach(blocks, root, key) and key in reach(blocks, h):
                            self.classes[pc] = "continue"
        self.taken = Counter()
        self.covered = set()

    def name(self, pc):
        return self.procs[self.owner[pc]][2] if pc in self.owner else "-"

    def kind(self, pc):
        if self.name(pc).startswith("ACTION.RUNTIME."):
            return "runtime"
        if self.owner.get(pc) in self.blocked:
            return "asm"
        return self.classes.get(pc, "local")

    def move(self, shift):
        # A non-relocated branch can only move rigidly. All other displacements
        # must still fit. No promotion, extra trampoline or speculative retry.
        new = set()
        for pc, t in self.branch.items():
            a, b = shift(pc), shift(t)
            if not -128 <= b - a - 2 <= 127 or (pc not in self.rel and b - a != t - pc):
                return None
            if crosses(a, b):
                new.add(pc)
        return self.old - new, new - self.old

    def trials(self):
        for i, (lo, hi, name) in enumerate(self.procs):
            if name.startswith("ACTION.RUNTIME.") or i in self.blocked:
                continue
            targets = [p for p in self.old if self.owner.get(p) == i]
            if not targets:
                continue
            # One independent insertion per trial. Start at the routine or
            # in the unreachable gap after a real JMP into a rotated test.
            for cut in [lo] + sorted(
                self.gaps & {self.branch[p] for p in targets if self.branch[p] < p}
            ):
                if not lo <= cut < hi:
                    continue
                if cut == lo and self.ends.get(cut) not in (0x4C, 0x60):
                    continue
                for k in range(1, 33):
                    yield ("start" if cut == lo else "gap", i, cut, k, pad(cut, k))
        # The next routine need not itself have a crossing.
        for i, ((a, b, n), (mid, c, m)) in enumerate(zip(self.procs, self.procs[1:])):
            if (
                mid != b
                or {i, i + 1} & self.blocked
                or any(x.startswith("ACTION.RUNTIME.") for x in (n, m))
                or any(self.ends.get(x) not in (0x4C, 0x60) for x in (a, b, c))
                or not any(a <= p < c for p in self.old)
            ):
                continue
            yield ("swap", i, b, 0, swap(a, b, c))


def pad(cut, k):
    return lambda x: x + k if x >= cut else x


def swap(a, b, c):
    return lambda x: x + c - b if a <= x < b else x - (b - a) if b <= x < c else x


def profile(im, row):
    t = Counter({int(p): n for p, n in row["taken"].items()})
    assert t.keys() <= im.branch.keys(), (im.case, row["proc"], t.keys() - im.branch.keys())
    im.taken.update(t)
    im.covered.add(row["proc"])
    cross = t.keys() & im.old
    return (
        im.case,
        row["proc"],
        row["cycles"],
        sum(t.values()),
        len(cross),
        sum(t[p] for p in cross if im.branch[p] < p),
        sum(t[p] for p in cross if im.branch[p] >= p),
    )


def main():
    profiles = json.loads((work / "profiles.json").read_text())
    images, sites, counts, changes = [], [], [], []
    budgets = defaultdict(list)
    for path in sorted((work / "probe").glob("*.json")):
        im = Image(path)
        for row in profiles:
            if row["case"] == im.case:
                counts.append(profile(im, row))
        back = {p for p, t in im.branch.items() if t < p}
        loops = {p for p in back if im.kind(p) in ("latch", "continue")}
        images.append(
            (
                im.case,
                len(im.xex),
                len(im.branch),
                len(im.old),
                len(back),
                len(back & im.old),
                len(loops),
                len(loops & im.old),
                sha256(im.xex).hexdigest(),
            )
        )
        for p in sorted(im.old):
            t = im.branch[p]
            sites.append(
                (
                    im.case,
                    im.name(p),
                    im.kind(p),
                    f"{p:04X}",
                    f"{t:04X}",
                    "back" if t < p else "forward",
                    int(t in im.gaps),
                    im.taken[p] if p in im.taken or im.name(p) in im.covered else "",
                )
            )
        for mode, i, cut, k, shift in im.trials():
            delta = im.move(shift)
            if not delta:
                continue
            gone, added = delta
            owners = {i, i + 1} if mode == "swap" else {i}
            fixed = {p for p in gone if im.owner.get(p) in owners}
            if not fixed:
                continue
            for cap in [0, 1, 2, 4, 8, 16, 32]:
                if (cap == 0) == (mode == "swap") and k <= cap:
                    budgets[cap].append(({(im.case, p) for p in gone & loops}, bool(added)))

            def describe(pts):
                return " ".join(f"{p:04X}" for p in sorted(pts))

            changes.append(
                (
                    im.case,
                    mode,
                    im.procs[i][2],
                    f"{cut:04X}",
                    k,
                    describe(gone),
                    describe(added),
                    len(fixed & loops),
                    sum(im.taken[p] for p in gone) - sum(im.taken[p] for p in added),
                )
            )
    assert len(images) == 62 and len(counts) == len(profiles)
    summary = []
    for cap, trials in sorted(budgets.items()):
        all_sites = set().union(*(s for s, _ in trials))
        clean = set().union(*(s for s, added in trials if not added))
        summary.append(
            (
                cap,
                len(trials),
                len(all_sites),
                len({c for c, _ in all_sites}),
                len(clean),
                len({c for c, _ in clean}),
            )
        )
    save("budget.csv", "max_bytes trials loops images no_new_loops no_new_images", summary)
    save(
        "images.csv",
        "case bytes relative crossing backward backward_cross loops loop_cross sha256",
        images,
    )
    save("crossings.csv", "case proc class pc target direction jump_before_target taken", sites)
    save("profiles.csv", "case proc cycles taken paid_sites backward_cycles forward_cycles", counts)
    save(
        "trials.csv", "case mode procedure cut bytes removed added own_loops sampled_delta", changes
    )


if __name__ == "__main__":
    assert __debug__
    main()
