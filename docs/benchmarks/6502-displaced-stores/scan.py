"""Count optimized NIR stores and independently follow selected address consumers."""

import csv
import json
import re
import sys
from collections import Counter, defaultdict
from hashlib import sha256
from pathlib import Path

history = Path("docs/benchmarks/6502-loop-ends-and-offsets")
sys.path.insert(0, str(history))
from inventory import save, work

reference = {
    row["case"]: row
    for row in csv.DictReader((history / "release/production.csv").open())
}


def kind(s):
    return re.match(r"\w+", s)[0]


def sub(s, key):
    return s.split(key + ": ", 1)[1]


def place(s):
    return sub(sub(s, "place"), "kind")


def short(name):
    return re.sub(r"\bM_\w+?_([A-Z0-9]+)_[0-9A-F]{8}\b", r"\1", name)


def shape(node):
    if kind(node) != "Binary":
        return kind(node)
    op = kind(sub(node, "op"))
    if kind(sub(node, "right")) == "IntegerConst":
        return op + "-k"
    if kind(sub(node, "left")) == "IntegerConst":
        return "k-" + op
    return op


def index(s):
    return sub(s, "index").split(", elem_ty: ", 1)[0]


def bits(s):
    return int(
        re.search(
            r"ty: (?:NirType \{ kind: Integer\()?NirIntegerType \{ bits: (\d+)", s
        )[1]
    )


def indexed(case, blocks, counts):
    defs = {}
    for b in blocks:
        for t in b["params"]:
            assert str(t) not in defs
            defs[str(t)] = "BlockParam"
        for op in b["ops"]:
            if m := re.search(r"dest: TempId\((\d+)\)", op):
                assert m[1] not in defs
                defs[m[1]] = op

    def resolve(s):
        if kind(s) == "Temp":
            return defs[re.search(r"id: TempId\((\d+)\)", s)[1]]
        return s

    def strip_casts(s):
        v = resolve(s)
        while kind(v) == "Cast":
            v = resolve(sub(v, "src"))
        return v

    def render(s):
        v = strip_casts(s)
        k = kind(v)
        if k == "IntegerConst":
            return kind(sub(v, "bits"))
        if k in ("Load", "VolatileLoad", "AddrOf"):
            p = place(v)
            if kind(p) == "Index":
                return render(sub(p, "base_addr")) + "[" + render(index(p)) + "]"
            if m := re.search(r'name: "([^"]+)"', p):
                return short(m[1])
            return kind(p)
        if k == "Binary":
            op = kind(sub(v, "op"))
            symbol = {
                "Add": "+",
                "Sub": "-",
                "Mul": "*",
                "Rsh": ">>",
                "Lsh": "<<",
                "And": "&",
                "Or": "|",
            }.get(op, op)
            return "(" + render(sub(v, "left")) + symbol + render(sub(v, "right")) + ")"
        if k == "PointerOffset":
            symbol = "-" if kind(sub(v, "subtract")) == "true" else "+"
            return render(sub(v, "base")) + symbol + render(sub(v, "offset"))
        return k

    for b in blocks:
        for i, s in enumerate(b["ops"]):
            if kind(s) not in ("Store", "VolatileStore"):
                continue
            p = place(s)
            if kind(p) == "Deref":
                counts["deref"] += 1
                counts["offset_pointer"] += int(
                    kind(strip_casts(sub(p, "addr"))) == "PointerOffset"
                )
            if "kind: Index {" not in s:
                continue
            assert kind(p) in ("Field", "Index") and s.count("kind: Index {") == 1
            ix = index(p)
            form = shape(strip_casts(ix))
            scale = int(re.search(r"elem_size: ByteSize\((\d+)\)", s)[1])
            displacement = form in ("Add-k", "k-Add", "Sub-k")
            rhs = sub(s, "src")
            v = strip_casts(rhs)
            copy = kind(v) in ("Load", "VolatileLoad") and kind(place(v)) == "Index"
            counts["indexed"] += 1
            counts["volatile"] += kind(s) == "VolatileStore"
            counts["field"] += kind(p) == "Field"
            counts["reverse"] += form == "k-Sub"
            counts["copies"] += copy
            if displacement:
                counts["displaced"] += 1
                counts["scale1"] += scale == 1
                counts["byte"] += scale == 1 and bits(ix) == 8
                counts["shifted_copy"] += copy
            if displacement or copy or form == "k-Sub":
                yield [
                    case,
                    b["routine"],
                    b["block"],
                    i,
                    kind(s),
                    kind(p),
                    render(sub(p, "base_addr")),
                    render(ix),
                    form,
                    bits(ix),
                    scale,
                    render(rhs),
                    int(copy),
                    int(displacement),
                ]


def addresses(case, j, counts):
    spans = {(r, b, i): (a, z) for r, b, i, a, z in j["spans"]}
    for b in j["blocks"]:
        # Exact pre-existing copy, counted independently of the NIR displacement.
        if "_BSORT_RUN_" in b["name"]:
            for i, op in enumerate(b["ops"]):
                if (
                    op.startswith("Store { dst: AbsoluteIndexedX")
                    and "offset: 1 }" in op
                ):
                    start, _ = spans[b["r"], b["block"], i - 1]
                    _, stop = spans[b["r"], b["block"], i]
                    assert bytes(j["bytes"][start:stop]) == bytes.fromhex(
                        "bd00809d0180"
                    )
                    counts["bsort"] += 1
        for i, s in enumerate(b["ops"]):
            if not s.startswith(("AdvanceAddress {", "MaterializeIndexedAddress {")):
                continue
            if "scale: 1 }" not in s or "consumer: IndirectIndexedY(" not in s:
                continue
            pair = re.search(r"MirFixedZpSlot\((\d+)\)", s)
            k, o = next(
                (k, o) for k, o in enumerate(b["ops"][i + 1 :], i + 1) if pair[0] in o
            )
            assert kind(o) in ("StoreIndirect", "LoadIndirect", "CompareIndirectBytes")
            if kind(sub(s, "index")) == "Word":
                counts["word_index"] += 1
                continue
            assert "index: Def(Reg(A))" in s
            a, _ = spans[b["r"], b["block"], i]
            _, z = spans[b["r"], b["block"], k]
            if kind(o) == "StoreIndirect":
                counts["pointer" if kind(s) == "AdvanceAddress" else "static"] += 1
                assert "offset: 0 }" in o
            yield [
                case,
                b["name"],
                b["block"],
                i,
                k,
                kind(s),
                kind(o),
                f"{int(pair[1]):02X}",
                f"{j['origin'] + a:04X}",
                z - a,
                b["after"][k],
            ]


if __name__ == "__main__":
    fields = [
        "indexed",
        "volatile",
        "field",
        "deref",
        "offset_pointer",
        "reverse",
        "copies",
        "displaced",
        "scale1",
        "byte",
        "shifted_copy",
        "bsort",
        "word_index",
        "pointer",
        "static",
    ]
    images, stores, uses = [], [], []
    assert len(reference) == 62
    for case, row in reference.items():
        path = work / "images" / case
        data = path.with_suffix(".xex").read_bytes()
        assert sha256(data).hexdigest() == row["sha256"]
        j = json.loads(path.with_suffix(".json").read_bytes())
        assert bytes(j["bytes"]) == data[6:-6]
        routines = defaultdict(list)
        counts = Counter()
        for b in json.loads(path.with_suffix(".nir").read_bytes())["blocks"]:
            routines[b["routine"]].append(b)
        for blocks in routines.values():
            stores.extend(indexed(case, blocks, counts))
        uses.extend(addresses(case, j, counts))
        images.append([case, len(data), *(counts[f] for f in fields), row["sha256"]])
    save("images.csv", "case bytes " + " ".join(fields) + " sha256", images)
    save(
        "stores.csv",
        "case routine block op store place base index form bits scale value indexed_rhs displaced",
        stores,
    )
    save(
        "addresses.csv",
        "case routine block prep use kind consumer pair pc span live",
        uses,
    )
    print(dict(zip(fields, map(sum, list(zip(*images))[2:-1]))))
