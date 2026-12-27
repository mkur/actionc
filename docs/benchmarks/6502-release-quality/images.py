"""Reconcile packaged bytes, final procedure ranges and compiler-allocated storage."""
from collections import Counter, defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import sys

from matrix import GOALS, cases, controls, read, write


def addr(n):
    return f"${n:04X}"


def zp(points):
    """Inclusive runs of occupied bytes, preserving holes."""
    runs = []
    for p in sorted(points):
        assert 0 <= p < 256
        if runs and runs[-1][1] == p:
            runs[-1][1] += 1
        else:
            runs.append([p, p + 1])
    return " ".join(f"{a:02X}" if b == a + 1 else f"{a:02X}-{b - 1:02X}" for a, b in runs)


def code(row, listing, start, end, procedures):
    # The listing's embedded runtime ranges are inclusive. PROC ends are exclusive.
    runtime = set()
    for lo, hi in re.findall(r"^; (?:Embedded runtime|Runtime range): \$(\w+) -> \$(\w+)", listing, re.M):
        span = set(range(int(lo, 16), int(hi, 16) + 1))
        assert not runtime & span
        runtime.update(span)
    pattern = r"^; ===== PROC (.+?) \$([\dA-F]{4})\.\.\$([\dA-F]{4})"
    procs = re.findall(pattern, listing, re.M)
    data_end = cursor = int(procs[0][1], 16)
    sizes = Counter()
    for name, lo, hi in procs:
        a, b = int(lo, 16), int(hi, 16)
        assert cursor == a <= b <= end
        cursor = b
        if name.startswith("ACTION.RUNTIME."):
            kind = "runtime"
            span = set(range(a, b))
            assert span <= runtime
            runtime -= span
        elif name.startswith("ACTIONC.OUTLINE."):
            kind = "outline"
        else:
            kind = "program"
        sizes[kind] += b - a
        entry = procedures.setdefault((row["case"], name), dict(case=row["case"], procedure=name, kind=kind))
        goal = row["goal"]
        assert entry["kind"] == kind and goal not in entry
        entry[goal] = (addr(a), b - a)
    assert cursor == end and runtime <= set(range(start, data_end))
    assert data_end - start + sum(sizes.values()) == end - start
    row.update(data_bytes=data_end - start, runtime_data_subset=len(runtime),
               program_code=sizes["program"], runtime_code=sizes["runtime"],
               outline_code=sizes["outline"])


def storage(row, data, obj, start, end):
    # Classify fixed and alias symbols by MIR identity before considering addresses.
    fixed, aliases = set(), set()
    for line in data["globals"]:
        m = re.match(r"global g\d+ (.+?): .*? (absolute|alias) ", line)
        if m:
            (fixed if m[2] == "absolute" else aliases).add(("Global", m[1]))
    names = {r["id"]: r["name"] for r in data["routines"]}
    lanes = set()
    for f in data["frames"]:
        scope = f'Routine("{names[f["routine"]]}")'
        for s in f["slots"]:
            if s["alias_local"] is not None:
                aliases.add((scope, s["name"]))
            if s["home"]["kind"] == "absolute":
                fixed.add((scope, s["name"]))
        for binding in f["parameter_bindings"] or []:
            lanes.update(lane["address"] for lane in binding["lanes"] or [] if "address" in lane)

    sets = defaultdict(set)
    labels = defaultdict(list)
    deferred = set()
    panels = set()
    for symbol in data["symbols"]:
        scope, name = symbol["scope"], symbol["name"]
        key = scope, name
        a, n = symbol["address"], symbol["bytes"]
        span = set(range(a, a + n))
        if key in aliases:
            kind = "alias"
        elif key in fixed:
            kind = "fixed"
        else:
            kind = symbol["kind"]
        if a < 256:
            assert kind in ("Parameter", "Local", "fixed", "alias")
            sets[kind].update(span)
            if kind in ("fixed", "alias"):
                labels[kind].append(f"{name}={zp(span)}")
        elif kind not in ("fixed", "alias"):
            assert a >= start, symbol
            if a >= end:
                assert not deferred & span, symbol
                deferred.update(span)
                if scope == 'Routine("SetWin")' and name in {
                        "lp_PathBuf", "rp_PathBuf", "lp_DirBuf", "rp_DirBuf", "lp_v", "rp_v"}:
                    panels.update(span)
            else:
                assert a + n <= end, symbol
        if name == "buffer" and scope == "Global" and row["case"].startswith("tn"):
            offset = 6 + a - start
            buffer = int.from_bytes(obj[offset:offset + 2], "little")
    assert deferred == set(range(end, end + len(deferred)))
    occupied = end + len(deferred)
    row.update(deferred_bytes=len(deferred), occupied_end_excl=addr(occupied), panel_bytes=len(panels))
    if row["case"].startswith("tn"):
        assert buffer == occupied and len(panels) == 2696
    for event in data["homes"]:
        a, n = event["address"], event["bytes"]
        kind = event["home"]["kind"]
        if kind == "virtual-zp":
            assert a is not None and a < 256
        if a is not None and a < 256 and kind in ("virtual-zp", "fixed-zp", "absolute"):
            sets[kind].update(range(a, a + n))
    params, locals_, temps = sets["Parameter"], sets["Local"], sets["virtual-zp"]
    assert params == lanes, (params - lanes, lanes - params)
    homes = params | locals_
    row.update(zp_assigned=len(homes | temps), zp_homes=len(homes), zp_temp=len(temps),
               zp_param_addrs=zp(params), zp_local_addrs=zp(locals_), zp_temp_addrs=zp(temps),
               zp_fixed_symbols=" ".join(labels["fixed"]), zp_alias_symbols=" ".join(labels["alias"]),
               zp_fixed_operands=zp(sets["fixed-zp"]), zp_absolute_operands=zp(sets["absolute"]))


def measure(work, row, origin, procedures):
    stem = work / row["goal"] / row["case"]
    obj = stem.with_suffix(".xex").read_bytes()
    assert len(obj) == int(row["xex_bytes"]) and sha256(obj).hexdigest() == row["sha256"]
    assert obj[:2] == bytes.fromhex("ffff") and obj[-6:-2] == bytes.fromhex("e202e302")
    start = int.from_bytes(obj[2:4], "little")
    end = int.from_bytes(obj[4:6], "little") + 1
    entry = int.from_bytes(obj[-2:], "little")
    assert start == origin and start <= entry < end and len(obj) == end - start + 12
    row.update(origin=addr(start), main_end_excl=addr(end), main_bytes=end - start, runad=addr(entry))
    listing = stem.with_suffix(".asm").read_text().replace("\r\n", "\n")
    code(row, listing, start, end, procedures)
    data = json.loads(stem.with_suffix(".json").read_text())
    storage(row, data, obj, start, end)
    row.update(materializations=data["materializations"], emissions=data["emission_invocations"])


def main(work):
    refs = controls()
    builds = {(r["case"], r["goal"]): r for r in read(work / "builds.csv")}
    assert len(builds) == 248
    images, procedures = [], {}
    for case in cases(work):
        name = case["case"]
        for goal in GOALS:
            row = builds[name, goal]
            assert (int(row["xex_bytes"]), row["sha256"]) == refs[name, goal]
            row["delta_vs_O2"] = int(row["xex_bytes"]) - refs[name, "O2"][0]
            row["default_wall_s"] = builds[name, "default"]["wall_s"] if goal == "O2" else ""
            measure(work, row, int(case["origin"], 16), procedures)
            images.append(row)
    sizes = []
    for p in procedures.values():
        for goal in GOALS:
            p[goal + "_start"], p[goal + "_bytes"] = p.pop(goal, ("", ""))
        sizes.append(p)
    write(work / "procedures.csv", sizes)
    write(work / "images.csv", images)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
