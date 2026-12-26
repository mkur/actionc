"""Measure only calls and bodies that survive in the production listing."""
from collections import Counter
import csv
from hashlib import sha256
from pathlib import Path
import re
import sys

work = Path(sys.argv[1]).resolve()
images = work / "images"
label = "proc_ACTIONC_OUTLINE_Scale2"
read = "LDA ($AC),Y"
ax = ["INY", read, "TAX", "DEY", read]
# Added bytes after address preparation, before RTS.
extensions = {"high": ax, "low": [read], "advance": [read, "INY"],
              "delay": [read, "TAX", "INY", read]}
modes = ["base", "high", "low", "advance", "delay", "suffix"]


def save(name, header, rows):
    with (work / name).open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(header.split())
        writer.writerows(rows)


def parse(text):
    lines = text.splitlines()
    ops = [line.split(";", 1)[0].strip() for line in lines]
    groups = {}
    for i, op in enumerate(ops):
        if op.startswith(label) and op.endswith(":"):
            base = ops[i+3].removeprefix("LDA.A ")
            head = ["ASL", "TAY", "LDA.A "+base, "STA.Z $AC", "LDA.A "+base+"+1",
                    "ADC #$00", "STA.Z $AD"]
            assert ops[i+1:i+9] == head + ["RTS"]
            groups[op[:-1]] = (i, base, head, [])
    routine = ""
    for i, op in enumerate(ops):
        if lines[i].startswith("; ===== PROC "):
            routine = lines[i].split()[3]
        if not op.startswith("JSR.A " + label):
            continue
        name = op.split()[1]
        if ops[i+1:i+6] == ax:
            kind, stores = "high", []
        elif ops[i+1] == read:
            j = i + 2
            while ops[j].startswith(("STA.Z ", "STA.A ")):
                j += 1
            assert j > i+2 and ops[j:j+2] == ["INY", read]
            kind, stores = "low", ops[i+2:j]
        else:
            assert ops[i+2] == "STA ($AC),Y"
            kind, stores = "write", []
        groups[name][3].append((i, routine, kind, stores))
    assert all(len(sites) >= 2 for _, _, _, sites in groups.values())
    return groups


def choose(counts, mode):
    # The existing 15-byte body can disappear only after moving its last user.
    # This corpus always leaves either zero or at least two unmodified users.
    choices = [(0, ())]
    for selected in [("high",), ("low",), ("high", "low")]:
        if mode in ("base", "suffix") or ("low" in selected and mode == "high"):
            continue
        if not all(counts[k] for k in selected):
            continue
        left = counts.total() - sum(counts[k] for k in selected)
        saving = 15 if not left else 0
        assert left != 1
        if "high" in selected:
            saving += 7 * counts["high"] - 22
        if "low" in selected:
            removed, cost = {"low": (2, 17), "advance": (3, 18), "delay": (5, 21)}[mode]
            saving += removed * counts["low"] - cost
        choices.append((saving, selected))
    return max(choices, key=lambda x: x[0])


def emit(ops):
    return ["        " + op + " ; audit" for op in ops]


def trial(text, mode):
    lines = text.splitlines()
    groups = parse(text)
    edits, saved, helpers = [], 0, []
    high_sites = sum(s[2] == "high" for *_, sites in groups.values() for s in sites)
    suffix = mode == "suffix" and 4 * high_sites > 8
    for name, (start, base, head, sites) in groups.items():
        counts = Counter(s[2] for s in sites)
        gain, selected = choose(counts, mode)
        saved += gain
        bodies = []
        if any(s[2] not in selected for s in sites):
            bodies += [name + ":"] + emit(head + ["RTS"])
        for kind in selected:
            variant = "high" if kind == "high" else mode
            target = name + "_" + variant
            bodies += [target + ":"] + emit(head + extensions[variant] + ["RTS"])
            helpers.append((target, base, variant))
        if selected:
            edits.append((start, start+9, bodies))
        for i, _, kind, stores in sites:
            # Measure the complete read through its second LDA, including
            # any intervening stores. Labels emit no bytes.
            if kind in ("high", "low"):
                end = i+6 if kind == "high" else i+4+len(stores)
                edits.append((i, i, [f"audit_start_{i}:"]))
                edits.append((end, end, [f"audit_stop_{i}:"]))
            if suffix and kind == "high":
                edits.append((i+1, i+6, emit(["JSR.A audit_suffix"])))
            if kind not in selected:
                continue
            variant = "high" if kind == "high" else mode
            ops = ["JSR.A " + name + "_" + variant]
            if kind == "high":
                end = i+6
            elif mode == "low":
                end = i+2
            elif mode == "advance":
                ops.extend(stores)
                end = i+3+len(stores)
            else:
                ops.extend("STX" + store[3:] for store in stores)
                end = i+4+len(stores)
            edits.append((i, end, emit(ops)))
    if suffix:
        saved = 4 * high_sites - 8
        pos = lines.index("; Atari RUNAD segment.")
        edits.append((pos, pos, ["audit_suffix:"] + emit(ax + ["RTS"])))
        helpers.append(("audit_suffix", "", "suffix"))
    limit = len(lines)
    for begin, end, repl in sorted(edits, reverse=True):
        assert end <= limit
        lines[begin:end] = repl
        limit = begin
    return "\n".join(lines)+"\n", saved, helpers


def inventory():
    rows, calls, bodies = [], [], []
    for path in sorted(images.glob("*.asm")):
        name = path.stem
        data = path.with_suffix(".xex").read_bytes()
        text = path.read_text().replace("\r\n", "\n")
        groups = parse(text)
        assert parse(text.replace("\n", "\r\n")) == groups
        rows.append([name, len(data), sha256(data).hexdigest(), len(groups),
                     sum(len(g[3]) for g in groups.values())])
        for _, base, _, sites in groups.values():
            counts = Counter(s[2] for s in sites)
            bodies.append([name, base, counts["high"], counts["low"], counts["write"],
                           *[choose(counts, m)[0] for m in modes[1:5]]])
            for i, routine, kind, stores in sites:
                addr = text.splitlines()[i].split("; $")[1][:4]
                calls.append([name, base, routine, addr, kind, " / ".join(stores)])
    assert len(rows) == 62
    save("images.csv", "case bytes sha256 bodies calls", rows)
    save("sites.csv", "case base routine pc kind intervening_stores", calls)
    save("groups.csv", "case base high low write save_high save_low save_advance save_delay", bodies)


if __name__ == "__main__":
    inventory()
