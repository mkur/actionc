"""Linked counterfactuals for the practice image at 1015da56. Run from repo root."""
import csv
from pathlib import Path
import re
import subprocess
import sys


HERE = Path(__file__).resolve().parent
REF = HERE.parent / "6502-codegen-refresh"
sys.path[:0] = [str(REF), str(HERE.parent / "6502-multiplication-specializations")]
import probe
import trials

# Same immediate change as MultBShift3. Keep the final multiplicand in $83,
# the product in $86/$87 and zeroes in $82/$84. $85 remains untouched.
EXACT = bytes.fromhex("85 83 a0 00 84 82 84 84 84 87 0a 26 87 ca d0 fa "
                      "65 83 90 02 e6 87 0a 26 87 0a 26 87 0a 26 87 85 86 a6 87 60")


def data(blob):
    return trials.instructions(".byte " + ",".join(f"${b:02X}" for b in blob))


def use_index(col):
    return ["LDY" + col, "CLC", "ADC.A global_ROOM_cells", "STA.Z $AC", "TXA",
            "ADC.A global_ROOM_cells+1", "STA.Z $AD"]


def scale(text, site, method):
    take = site == "TakeItem"
    y = "local_PLAY_TakeItem_y" if take else "param_PLAY_Support_y"
    col = ".Z local_PLAY_TakeItem_x" if take else ".A global_PLAY_col"
    high = "$E1" if take else "$E2"
    body = text.index("proc_PLAY_" + site + ":\n")
    start = (text.index("        LDA.Z " + y, text.index("loc_PLAY_TakeItem_7:\n", body))
             if take else text.index("        LDA #$28 ", body))
    end = text.index("        LDA ($AC),Y ", start)
    assert end < text.index("; ===== END PROC PLAY." + site, body)
    old = text[start:end]
    assert old.count("JSR.A") == 1 and "ADC" + col in old and "LDY #$00" in old
    if method == "index":
        # Keep the original multiply and its scratch effects.
        start = text.index("        STA.Z $E0 ", start)
        ops = use_index(col)
    elif method == "byte":
        # Only narrow the product on Support's accepted edge.
        assert not take
        end = text.index("        STA.Z $E0 ", start)
        ops = ["LDA.Z " + y, "LDX #$28 ; unsigned stride", "JSR.A proc_actionc_MultB ; word result"]
    else:
        table = method.startswith("table")
        if table:
            ops = ["LDX.Z " + y, "LDA.A audit_low,X", "CLC"]
            load_hi = "LDA.A audit_high,X"
        else:
            # 4y <= 76, 5y <= 95, 10y <= 190. C is clear on both ADCs.
            ops = ["LDA.Z " + y, "ASL", "ASL", "ADC.Z " + y, "LDX #$00",
                   "STX.Z " + high, "ASL", "ASL", "ROL.Z " + high, "ASL", "ROL.Z " + high]
            load_hi = "LDA.Z " + high
        if method.endswith("-y"):
            ops += ["LDY" + col]
        else:
            ops += ["ADC" + col, "STA.Z $E0", load_hi, "ADC #$00",
                    "STA.Z " + high, "LDA.Z $E0", "CLC"]
            load_hi = "LDA.Z " + high
        ops += ["ADC.A global_ROOM_cells", "STA.Z $AC", load_hi,
                "ADC.A global_ROOM_cells+1", "STA.Z $AD"]
        if not method.endswith("-y"):
            ops += ["LDY #$00"]
    return (text[:start] + f"audit_{site}:\n" + trials.instructions(*ops)
            + f"audit_{site}_end:\n" + text[end:])


def enemies(text, method, count):
    """Also price one or all three guarded enemy accesses. Keep spill allocations."""
    row = "local_PLAY_MoveEnemy_block0_block1_block2_r"
    col = ".Z local_PLAY_MoveEnemy_block0_block1_c"
    table = method.startswith("table")
    indexed = method.endswith("-y")
    stop = text.index("; ===== END PROC PLAY.MoveEnemy")
    calls = [m.start() for m in re.finditer("        LDX #\\$28 ", text)
             if text.index("proc_PLAY_MoveEnemy:") < m.start() < stop]
    assert len(calls) == 3
    for i in reversed(range(count)):
        at = calls[i]
        # The lower neighbor's guard already has r in A.
        head = "        CLC " if i == 1 else "        LDA.Z " + row
        start = text.rindex(head, 0, at)
        end = text.index("        LDA ($AC),Y ", at)
        old = text[start:end]
        assert old.count("JSR.A proc_actionc_MultB ") == 1 and "ADC" + col in old
        if method == "index":
            start = text.index("\n", text.index("JSR.A proc_actionc_MultB ", at)) + 1
            text = (text[:start] + f"audit_enemy{i}:\n" + trials.instructions(*use_index(col))
                    + f"audit_enemy{i}_end:\n" + text[end:])
            continue
        hi = re.search(r"STX(\.A spill_PLAY_MoveEnemy_\d+)", old)[1]
        if table:
            ops = [["LDX.Z " + row], ["TAX", "INX"], ["LDX.Z " + row, "DEX"]][i]
            ops += ["LDA.A audit_low,X", "CLC"]
            load_hi = "LDA.A audit_high,X"
        else:
            ops = [] if i == 1 else ["LDA.Z " + row]
            ops += ["ASL", "ASL", "ADC.Z " + row]
            ops += [[], ["ADC #$05"], ["SEC", "SBC #$05"]][i]
            ops += ["LDX #$00", "STX" + hi, "ASL", "ASL", "ROL" + hi, "ASL", "ROL" + hi]
            load_hi = "LDA" + hi
        if indexed:
            ops += ["LDY" + col]
        else:
            lo = re.search(r"ADC\.Z local_PLAY_MoveEnemy_.*\n        STA(\.[AZ] [^ ]+)", old)[1]
            ops += ["ADC" + col, "STA" + lo, load_hi, "ADC #$00", "STA" + hi, "LDA" + lo, "CLC"]
            load_hi = "LDA" + hi
        ops += ["ADC.A global_ROOM_cells", "STA.Z $AC", load_hi,
                "ADC.A global_ROOM_cells+1", "STA.Z $AD"]
        if not indexed:
            ops += ["LDY #$00"]
        text = (text[:start] + f"audit_enemy{i}:\n" + trials.instructions(*ops)
                + f"audit_enemy{i}_end:\n" + text[end:])
    return text


def variants(text):
    yield "control", text
    yield "take", scale(text, "TakeItem", "shift")
    yield "support", scale(text, "Support", "shift")
    index = scale(scale(text, "Support", "index"), "TakeItem", "index")
    yield "index", index
    yield "index-five", enemies(index, "index", 3)
    yield "index-five-shared", probe.change(enemies(index, "index", 3))[0]
    opts = {"": text, "byte": scale(text, "Support", "byte")}
    for method in ["shift", "table", "shift-y", "table-y"]:
        trial = scale(scale(text, "Support", method), "TakeItem", method)
        if method.startswith("table"):
            values = [i * 40 for i in range(20)]
            block = ("audit_low:\n" + data(v & 255 for v in values)
                     + "audit_high:\n" + data(v >> 8 for v in values))
            assert trial.count("global_ROOM_foes:\n") == 1
            trial = trial.replace("global_ROOM_foes:\n", block + "global_ROOM_foes:\n")
        opts[method] = trial
    for name, trial in opts.items():
        if name:
            yield name, trial
        if name in ("table", "shift"):
            yield name + "-three", enemies(trial, name, 1)
        if name in ("table", "shift", "table-y", "shift-y"):
            extended = enemies(trial, name, 3)
            yield name + "-five", extended
            changed, counts = probe.change(extended)
            assert counts == {40: 3, 24: 1}
            yield name + "-five-shared", changed
        if name.endswith("-y"):
            continue
        changed, counts = probe.change(trial)
        assert counts == {40: 7 + (name == "byte") - (name in ("table", "shift")), 24: 1}
        prefix = name + "-" if name else ""
        yield prefix + "shared", changed
        assert changed.count(data(probe.body(3))) == 1
        yield prefix + "exact", changed.replace(data(probe.body(3)), data(EXACT))


def build(root):
    trials.out = root
    trials.base = root / "base"
    for runtime in ("standalone", "cart"):
        case = "robot-" + runtime
        source = (trials.base / (case + ".asm")).read_text()
        lf = list(variants(source))
        crlf = source.replace("\n", "\r\n")
        assert list(variants(crlf.replace("\r\n", "\n"))) == lf
        for name, asm in lf:
            trials.assemble(case, name, asm)
    return [name for name, _ in lf]


def run(roots):
    rows = []
    for root in roots:
        names = build(root)
        subprocess.run([sys.executable, "-B", REF / "practice.py", root, *names], check=True)
        for name in names:
            folder = root / name
            sizes = [(folder / f"robot-{rt}.xex").stat().st_size for rt in ("cart", "standalone")]
            runs = re.findall(r"^actors=(true|false) xex=(\d+) play=(\d+) draw=(\d+) peak=(\d+)",
                              (folder / "practice.log").read_text(), re.M)
            assert len(runs) == 2
            for actors, xex, logic, draw, peak in runs:
                assert int(xex) == sizes[1]
                rows.append([root.name, name, *sizes, 4 if actors == "true" else 0,
                             logic, draw, int(logic) + int(draw), peak])
    with (roots[0].parent / "rows.csv").open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow("origin build cart_bytes standalone_bytes enemies play draw total peak".split())
        writer.writerows(rows)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable assertions")
    run([Path(s).resolve() for s in sys.argv[1:]])
