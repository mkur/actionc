"""Audit selected, physically emitted MIR at a746c6e3. Deliberately fail on shape drift."""

import csv
import json
import re
import sys
from collections import Counter, defaultdict
from dataclasses import dataclass
from hashlib import sha256
from pathlib import Path

sys.path.append("docs/benchmarks/6502-branch-destinations")
from sites import save, work

production = Path("docs/benchmarks/6502-branch-destinations/release/production.csv")
reference = {r["case"]: r["sha256"] for r in csv.DictReader(production.open())}


@dataclass(frozen=True)
class Edit:
    start: int
    end: int
    form: str
    saved: int
    # Each tuple is one replacement instruction. Copy an operand from a
    # control PC (including any relocation), or use a one-byte instruction.
    instructions: tuple


def moved(pc, edits):
    return pc - sum(e.saved for e in edits if e.end <= pc)


def instructions(text, origin):
    return {
        int(m[2], 16) - origin: (i, m[1])
        for i, line in enumerate(text.splitlines())
        if (m := re.match(r"^        (\S+.*?) +; \$([0-9A-F]{4}): ", line))
    }


class Image:
    def __init__(self, case):
        self.case = case
        path = work / "images" / case
        self.xex = path.with_suffix(".xex").read_bytes()
        assert sha256(self.xex).hexdigest() == reference[case]
        self.listing = path.with_suffix(".asm").read_bytes().decode().replace("\r\n", "\n")
        j = json.loads(path.with_suffix(".json").read_bytes())
        self.origin = j["origin"]
        self.lines = instructions(self.listing, self.origin)
        self.code = bytes(j["bytes"])
        assert self.code == self.xex[6:-6]
        self.fix = {a: (t, d, k) for a, w, t, d, k in j["fixups"]}
        self.pins = Counter(t + d for t, d, k in self.fix.values())
        self.pins[int.from_bytes(self.xex[-2:], "little") - self.origin] += 1
        self.blocks = {(b["r"], b["block"]): b for b in j["blocks"]}
        self.spans = {(r, b, i): (p, q) for r, b, i, p, q in j["spans"]}
        self.pred = defaultdict(list)
        for (r, _), b in self.blocks.items():
            for t in b["targets"]:
                self.pred[r, t].append(b)
        self.loops, self.indices, self.tests = [], [], []
        self.back = self.byte = 0
        self.selected = defaultdict(list)
        for b in self.blocks.values():
            self.loop(b)
            self.offsets(b)
            self.runs(b)
        for b in self.blocks.values():
            self.test_one(b)
        assert set(self.selected["zero"]) <= set(self.selected["compare"])

    def pc(self, p):
        return f"{p + self.origin:04X}"

    def span(self, b, i):
        return self.spans[b["r"], b["block"], i]

    def target(self, p, kind):
        t, d, k = self.fix[p + 1]
        assert k == kind and d == 0
        return t

    def choose(self, group, e):
        assert e.saved > 0 and not any(self.pins[p] for p in range(e.start + 1, e.end))
        self.selected[group].append(e)

    def loop(self, b):
        p, end, r = b["term"], b["end"], b["r"]
        c = self.code
        if b["kind"] != "jump" or p is None or end != p + 3 or c[p] != 0x4C:
            return
        dest = self.target(p, "Word16")
        if dest >= p or self.blocks[r, b["targets"][0]]["start"] != dest:
            return
        self.back += 1
        ops = b["ops"]
        if not ops or not re.match(r"Update(Mem .*width: Byte|Reg )", ops[-1]):
            return
        self.byte += 1
        u = b["start"]
        if len(ops) != 1 or c[u - 2] not in (0x90, 0xB0):
            return
        q = u - 2
        g = next(
            (
                v
                for v in self.pred[r, b["block"]]
                if v["term"] == q and v["end"] == u and v["kind"] == "branch"
            ),
            None,
        )
        if not g:
            return
        assert self.span(b, 0) == (u, p) and c[u] in (0xE6, 0xEE, 0xC6, 0xCE, 0xE8, 0xC8, 0xCA, 0x88)
        skip = self.target(q, "Relative8")
        header = self.blocks[r, b["targets"][0]]
        (other,) = [self.blocks[r, t] for t in g["targets"] if t != b["block"]]
        assert other["start"] == skip
        live = set(header["entry"] + other["entry"])
        up = c[q - 2 : q + 1] == b"\xc9\xff\xb0" and c[u] in (0xE6, 0xEE)
        down = c[q - 2 : q + 1] == b"\xc9\x01\x90" and c[u] in (0xC6, 0xCE)
        kind = "up" if up else "down" if down else "other"
        if up or down:
            a = q - 2 - (p - u)
            mem = ops[0].split("mem: ")[1].split(", width:")[0]
            assert f"Direct({mem})" in g["ops"][-2]
            assert c[a] in (0xA5, 0xAD) and c[a + 1 : q - 2] == c[u + 1 : p]
        protected = (
            len(self.pred[r, b["block"]]) != 1
            or g["protected"]
            or b["protected"]
            or any(self.pins[i] for i in range(u, end))
        )
        disp = dest - p - 2
        decision = "entry" if protected else "range" if disp < -128 else "take"
        if decision == "take":
            self.choose("carry", Edit(p, end, "carry", 1, ((c[q] ^ 0x20, p),)))
        alternative = ""
        if (up or down) and not protected:
            assert skip == end and not any(self.pins[i] for i in range(a + 1, end))
            if up:
                reg = next((k for k in "XY" if k not in live), None)
                if disp + 1 < -128:
                    alternative = "range"
                elif live.intersection("AC") or not reg:
                    alternative = "live"
                else:
                    alternative = reg
                    z = c[a] == 0xA5
                    load, step, store = (
                        (0xA6 if z else 0xAE, 0xE8, 0x86 if z else 0x8E)
                        if reg == "X"
                        else (0xA4 if z else 0xAC, 0xC8, 0x84 if z else 0x8C)
                    )
                    self.choose(
                        "register",
                        Edit(a, end, reg, 2, ((load, a), (step, None), (0xF0, q), (store, u), (0xD0, p))),
                    )
            elif "C" in live or set(other["entry"]).intersection("NZ"):
                alternative = "live"
            else:
                alternative = "zero"
                self.choose("zero", Edit(q - 2, u, "zero", 2, ((0xF0, q),)))
        self.loops.append(
            [
                self.case,
                b["name"],
                b["block"],
                self.pc(p),
                kind,
                self.lines[u][1],
                self.lines[q][1][:3],
                disp,
                header["entry"],
                other["entry"],
                decision,
                alternative,
            ]
        )

    def test_one(self, b):
        # Generalization of the descending guard, including the inverse
        # polarity and the branch around a JMP. Keep the two edges intact.
        p, ops = b["term"], b["ops"]
        if (
            b["kind"] != "branch"
            or p is None
            or self.code[p - 2 : p + 1] not in (bytes.fromhex("c90190"), bytes.fromhex("c901b0"))
        ):
            return
        assert ops[-1].endswith("left: Def(Reg(A)), right: ConstU8(1), width: Byte, signed: false }")
        assert "FusedCompare" in b["transfer"] or "FlagTest(CSet)" in b["transfer"]
        assert self.span(b, len(ops) - 1) == (p - 2, p)
        live = set().union(*(self.blocks[b["r"], t]["entry"] for t in b["targets"]))
        if len(ops) == 1:
            decision = "no local load"
        elif live.intersection("CNZ"):
            decision = "live"
        else:
            a, q = self.span(b, len(ops) - 2)
            assert ops[-2].startswith("Load { dst: Reg(A), src: Direct(")
            assert self.code[a] in (0xA5, 0xAD) and q == p - 2 and not b["protected"]
            assert not self.pins[q] and b["end"] - p in (2, 5)
            self.target(p, "Relative8")
            op = 0xF0 if self.code[p] == 0x90 else 0xD0
            e = Edit(q, p + 2, "zero", 2, ((op, p),))
            decision = "down" if e in self.selected["zero"] else "additional"
            self.choose("compare", e if decision == "down" else Edit(q, p + 2, "test", 2, e.instructions))
        self.tests.append(
            [
                self.case,
                b["name"],
                b["block"],
                self.pc(p),
                self.lines[p][1][:3],
                "".join(sorted(live)),
                decision,
            ]
        )

    def offsets(self, b):
        ops = b["ops"]
        c = self.code
        for i, op in enumerate(ops[:-1]):
            m = re.match(
                r"Binary { op: (Add|Sub), dst: Reg\(A\), left: Def\(Reg\(A\)\), right: ConstU8\((\d+)\), width: Byte",
                op,
            )
            if not m:
                continue
            d = int(m[2]) * (1 if m[1] == "Add" else -1)
            nxt = ops[i + 1]
            move = nxt == "Move { dst: Reg(Y), src: Def(Reg(A)), width: Byte }"
            if not move and not nxt.startswith(("AdvanceAddress ", "MaterializeIndexedAddress ")):
                continue
            if (b["r"], b["block"], i) not in self.spans:
                assert "carry_out: Produce" in op
                self.indices.append(
                    [
                        self.case,
                        b["name"],
                        b["block"],
                        "",
                        "Y",
                        d,
                        b["after"][i + 1],
                        "outlined carry chain",
                        0,
                    ]
                )
                continue
            p, q = self.span(b, i)
            y, end = self.span(b, i + 1)
            assert q == y
            live = b["after"][i + 1]
            group = "Y" if move else nxt.split()[0]
            saved = 0
            if "carry_out: Ignore" not in op:
                reason = "carry chain"
            elif not move and "scale: 1 " not in nxt:
                reason = "scaled"
            elif move:
                use = ops[i + 2 : i + 4]
                access = next((s for s in use if "IndexedY" in s and s.startswith(("Load ", "Store "))), None)
                if not access:
                    reason = "other use"
                elif abs(d) >= 4:
                    reason = "cost"
                elif set(live).intersection("ACV"):
                    reason = "live"
                else:
                    assert c[p:end] == bytes([0x18 if d > 0 else 0x38, 0x69 if d > 0 else 0xE9, abs(d), 0xA8])
                    steps = ((0xC8 if d > 0 else 0x88, None),) * abs(d)
                    if i:
                        a, z = self.span(b, i - 1)
                        assert z == p and c[a] in (0xA5, 0xAD) and "src: Direct(" in ops[i - 1]
                        head = (0xA4 if c[a] == 0xA5 else 0xAC, a)
                    else:
                        a, head = p, (0xA8, None)
                    saved = 4 - abs(d) - int(not i)
                    reason = "step"
                    self.choose(reason, Edit(a, end, reason, saved, (head,) + steps))
            else:
                # The only unscaled adjusted pointer sites in this matrix.
                a, z = self.span(b, i - 1)
                r, s = self.span(b, i + 2)
                t, h = self.span(b, i + 3)
                w, finish = self.span(b, i + 4)
                live = b["after"][i + 4]
                assert (
                    "src: Direct(Global " in ops[i - 1]
                    and ops[i - 1].replace("dst: Reg(A)", "dst: Reg(Y)") == ops[i + 2]
                )
                assert z == p and end == r and s == t and h == w
                assert d == -2 and c[a] == 0xA5 and c[p:r] == bytes.fromhex("38e9021865aa85aaa90065ab85ab")
                assert (
                    c[r:t] == bytes([0xA4, c[a + 1]])
                    and c[t] == 0xB9
                    and c[w:finish] == bytes.fromhex("a00091aa")
                )
                if set(live).intersection("YCNZV"):
                    reason = "live"
                else:
                    reason = "pair"
                    saved = 16
                    self.choose(
                        reason,
                        Edit(
                            a,
                            finish,
                            reason,
                            saved,
                            ((0xA4, r), (0xB9, t), (0x88, None), (0x88, None), (0x91, w + 2)),
                        ),
                    )
                    if "X" not in live:
                        self.choose(
                            "both",
                            Edit(
                                a,
                                finish,
                                "both",
                                14,
                                ((0xA4, a), (0xA6, r), (0xBD, t), (0x88, None), (0x88, None), (0x91, w + 2)),
                            ),
                        )
            self.indices.append([self.case, b["name"], b["block"], self.pc(p), group, d, live, reason, saved])

    def runs(self, b):
        # Sensitivity to keeping Y across contiguous stores to the same table.
        ops = b["ops"]
        for i, op in enumerate(ops[:-1]):
            if not op.startswith("Load { dst: Reg(Y), src: Direct(Local ") or not ops[i + 1].startswith(
                "Store { dst: AbsoluteIndexedY"
            ):
                continue
            j = i + 2
            group = []
            while j + 4 < len(ops):
                d = len(group) + 1
                load, add, move, arg, store = ops[j : j + 5]
                if not (
                    load == op.replace("dst: Reg(Y)", "dst: Reg(A)")
                    and add.startswith("Binary { op: Add, dst: Reg(A), left: Def(Reg(A)), ")
                    and f"right: ConstU8({d}), width: Byte, carry_in: Some(Clear), carry_out: Ignore" in add
                    and move == "Move { dst: Reg(Y), src: Def(Reg(A)), width: Byte }"
                    and not set(b["after"][j + 2]).intersection("ACV")
                    and arg.startswith("Load { dst: Reg(A), src: Direct(Param ")
                    and store == ops[i + 1]
                ):
                    break
                a, _ = self.span(b, j)
                _, e = self.span(b, j + 2)
                st, _ = self.span(b, j + 4)
                assert self.code[a] == 0xAD and self.code[st] == 0x99 and e - a == 7
                # No possible byte index lets this store overwrite the offset.
                home, table = [self.target(x, "Word16") for x in (a, st)]
                assert not table <= home < table + 256 and not self.pins[a]
                group.append(Edit(a, e, "run", 6, ((0xC8, None),)))
                j += 5
            if len(group) > 1:
                for edit in group:
                    self.choose("run", edit)


def plans(im):
    s = im.selected
    up = {e.end for e in s["register"]}
    again = {e.start for e in s["run"]}

    def with_carry(tests):
        # Replacing CMP invalidates the concurrent carry rewrite on that edge.
        consumed = {e.end for e in tests}
        update = {b["term"]: b["start"] for b in im.blocks.values() if b["kind"] == "jump"}
        return tests + [e for e in s["carry"] if update[e.start] not in consumed]

    loops = with_carry(s["zero"])
    general = with_carry(s["compare"])
    regs = s["register"] + [e for e in general if e.end not in up]
    run = s["run"] + [e for e in s["step"] if e.start not in again]
    offsets = s["step"] + s["pair"]
    return {
        k: tuple(sorted(v, key=lambda e: e.start))
        for k, v in [
            ("base", []),
            ("carry", s["carry"]),
            ("loops", loops),
            ("step", s["step"]),
            ("offsets", offsets),
            ("local", s["carry"] + s["step"]),
            ("compare", s["compare"]),
            ("general", general + s["step"]),
            ("both", general + s["step"] + s["both"]),
            ("combined", general + offsets),
            ("register", regs + offsets),
            ("run", general + run + s["pair"]),
        ]
    }


if __name__ == "__main__":
    images = [Image(case) for case in reference]
    save(
        "loops.csv",
        "case routine block jump kind update guard displacement header_live exit_live carry alternative",
        [row for im in images for row in im.loops],
    )
    save(
        "compares.csv",
        "case routine block branch opcode live decision",
        [row for im in images for row in im.tests],
    )
    save(
        "indices.csv",
        "case routine block arithmetic consumer offset live decision saved",
        [row for im in images for row in im.indices],
    )
    print("backward jumps / byte updates", sum(i.back for i in images), sum(i.byte for i in images))
    print(Counter((s[4], *s[-2:]) for i in images for s in i.loops))
    print(Counter((s[4], s[-2]) for i in images for s in i.indices))
