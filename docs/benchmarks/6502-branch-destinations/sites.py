"""Find MIR transfers with their exact operand relocations, then try local redirections."""
from collections import Counter
import csv
from dataclasses import dataclass
from hashlib import sha256
import json
from pathlib import Path
import sys

work = Path(sys.argv[1]).resolve()
bench = Path("docs/benchmarks/6502-indexed-word-reads")
reference = {r["case"]: r["sha256"] for r in csv.DictReader((bench / "images.csv").open())}
modes = ("simple", "local", "shared", "combined")


def save(name, header, rows):
    with (work / name).open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(header.split())
        writer.writerows(rows)


@dataclass(frozen=True)
class Jump:
    pc: int
    owner: int
    block: int
    target: int
    key: tuple
    kind: str


@dataclass(frozen=True)
class Source:
    pc: int
    jump: Jump
    kind: str
    block: int


def moved(pc, deleted):
    return pc - 3 * sum(loc < pc for loc in deleted)


def displacement(p, target, deleted):
    return moved(target, deleted) - moved(p, deleted) - 2


def fits(p, target, deleted):
    return -128 <= displacement(p, target, deleted) <= 127


class Image:
    def __init__(self, case):
        self.case = case
        path = work / "images" / case
        self.xex = path.with_suffix(".xex").read_bytes()
        assert sha256(self.xex).hexdigest() == reference[case]
        self.listing = path.with_suffix(".asm").read_text().replace("\r\n", "\n")
        j = json.loads((work / "probe" / (case+".json")).read_text())
        self.origin = j["origin"]
        self.code = bytes(j["bytes"])
        assert self.code == self.xex[6:-6]
        self.fix = {a: (t, d, k) for a, w, t, d, k in j["fixups"]}
        assert len(self.fix) == len(j["fixups"])
        self.incoming = Counter(t+d for t, d, k in self.fix.values())
        self.blocks = {(b["r"], b["block"]): b for b in j["blocks"]}
        self.entries = Counter(b["start"] for b in j["blocks"])
        self.edges = Counter((b["r"], t) for b in j["blocks"] for t in b["targets"])
        self.jumps, self.sources = {}, []
        self.classify()
        # Do not introduce an entry inside a retained shared ending.
        # Conservatively protect the end of a block targeted by a redirect.
        redirects = {j.target for j in self.jumps.values() if j.kind == "outline"}
        self.protected = {j.pc for j in self.jumps.values() if j.kind == "jump"
                          and any(self.blocks[j.owner, j.block]["start"] <= t < j.pc for t in redirects)}
        self.stubs()

    def target(self, pc, kind):
        target, add, flag = self.fix[pc+1]
        assert flag == kind and not add
        return target

    def classify(self):
        for (r, block), b in self.blocks.items():
            p, e = b["term"], b["end"]
            if p is None:
                continue
            data = self.code[p:e]
            if len(data) == 3 and data[0] == 0x4c:
                self.record(b, p, "jump" if b["kind"] == "jump" else "outline")
            if b["kind"] != "branch" or len(data) not in (5, 8):
                continue
            assert data[0] & 31 == 16 and data[2] == 0x4c
            near = self.target(p, "Relative8")
            one = self.record(b, p+2, "arm")
            if near != p+5:
                continue
            if len(data) == 5:
                assert any(self.blocks[r, t]["start"] == e for t in b["targets"])
                self.sources.append(Source(p, one, "single", block))
            else:
                two = self.record(b, p+5, "arm")
                self.sources.append(Source(p, one, "first", block))
                self.sources.append(Source(p, two, "second", block))

    def record(self, b, q, kind):
        r, block = b["r"], b["block"]
        t = self.target(q, "Word16")
        assert self.code[q] == 0x4c and t+self.origin == int.from_bytes(self.code[q+1:q+3], "little")
        targets = [k for k in b["targets"] if self.blocks[r, k]["start"] == t]
        # An outlined return redirects to a retained suffix, not a local MIR successor.
        if kind == "outline" or (kind == "jump" and not targets):
            kind = "outline"
            key = ("outline", t)
        else:
            assert len(targets) == 1, (self.case, b, q, targets)
            key = ("block", targets[0])
        jump = Jump(q, r, block, t, key, kind)
        self.jumps[q] = jump
        return jump

    def stubs(self):
        for (r, block), b in self.blocks.items():
            p = b["term"]
            if b["kind"] != "branch" or p is None or p+2 != b["end"] or self.code[p+1] != 3:
                continue
            j = self.jumps.get(p+2)
            if j is None or j.owner != r or j.block not in b["targets"]:
                continue
            stub = self.blocks[r, j.block]
            if stub["start"] != p+2 or stub["end"] != p+5:
                continue
            assert self.target(p, "Relative8") == p+5
            self.sources.append(Source(p, j, "stub", block))

    def clear(self, src):
        j = src.jump
        if src.kind == "stub" and self.edges[j.owner, j.block] != 1:
            return False
        for offset in range(3):
            loc = j.pc + offset
            if self.entries[loc] != int(src.kind == "stub" and offset == 0):
                return False
            # The internal skip to the second JMP disappears with the long form.
            if self.incoming[loc] != int(src.kind == "second" and offset == 0):
                return False
        return not self.incoming[src.pc+1]

    def options(self, src, removed):
        j = src.jump
        return [a for a in self.jumps.values() if a.owner == j.owner and a.key == j.key
                and a.pc not in removed and a.pc not in self.protected
                and a.target == j.target and fits(src.pc, a.pc, removed)]

    def select(self, mode):
        allow_stub = mode in ("shared", "combined")
        selected, pinned, removed = {}, set(), set()
        # Prefer single long branches. An eight-byte terminator can still
        # lose one JMP when the other has been pinned as an entry.
        order = ["single", "second", "first", "stub"]
        for s in sorted(self.sources, key=lambda x: (order.index(x.kind), x.pc)):
            j, p = s.jump, s.pc
            if p in selected or j.pc in pinned or not self.clear(s):
                continue
            if (s.kind == "stub" and not allow_stub) or (mode == "simple" and s.kind != "single"):
                continue
            cuts = removed | {j.pc}
            if fits(p, j.target, cuts):
                if mode != "combined":
                    continue
                dest = j.target
            else:
                options = self.options(s, cuts)
                if not options:
                    continue
                anchor = min(options, key=lambda a: (a.kind != "jump" and a.pc not in pinned,
                                                       abs(displacement(p, a.pc, cuts)), a.pc))
                pinned.add(anchor.pc)
                dest = anchor.pc
            selected[p] = (s, dest)
            removed.add(j.pc)
        assert not pinned & removed
        assert all(fits(p, dest, removed) for p, (_, dest) in selected.items())
        return selected


if __name__ == "__main__":
    for case in reference:
        im = Image(case)
        groups = [im.select(m) for m in modes]
        if any(groups):
            print(case, [len(g)*3 for g in groups], [s.kind for s, d in groups[-1].values()])
