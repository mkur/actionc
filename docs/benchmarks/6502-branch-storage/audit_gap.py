"""Reconcile the qualified standalone -O2 images. Run from the repository root."""
from collections import Counter, defaultdict
import csv
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import tempfile

from qualify_storage import HERE, ROOT, driver


def listing(folder, image):
    """Check all main-segment bytes, including data outside procedure ranges."""
    start = int.from_bytes(image[2:4], "little")
    end = int.from_bytes(image[4:6], "little") + 1
    assert len(image) == end - start + 12 and image[-6:-2] == b"\xe2\x02\xe3\x02"
    pc = start
    sizes, data = {}, Counter()
    limit = label = None
    for line in (folder / "ranges.asm").read_text().splitlines():
        header = re.fullmatch(r"; ===== PROC (.+) \$(\w+)\.\.\$(\w+) =====", line)
        if header:
            name, lo, hi = header.groups()
            assert limit is None and name not in sizes and pc == int(lo, 16)
            limit = int(hi, 16)
            sizes[name] = limit - pc
        elif line.startswith("; ===== END PROC "):
            assert pc == limit
            limit = label = None
        elif limit is None and re.fullmatch(r"\w+:", line):
            label = line[:-1]
        row = re.search(r"; \$([0-9A-F]{4}): ((?:[0-9A-F]{2}\b *)+)", line)
        if row:
            encoded = bytes.fromhex(row[2])
            offset = 6 + pc - start
            assert pc == int(row[1], 16) and image[offset:offset + len(encoded)] == encoded
            if limit is None:
                data[label] += len(encoded)
            pc += len(encoded)
    assert limit is None and pc == end and sum(sizes.values()) + sum(data.values()) == end - start
    return sizes, data


def bodies(folder, snapshot):
    result = {}
    for line in (folder / snapshot["mir_file"]).read_text().splitlines():
        if line.startswith("routine r"):
            current = int(line.split()[1][1:])
            result[current] = []
        elif result:
            result[current].append(line.strip())
    return result


def evidence(folder):
    """Distinguish a proposal from the frame actually sent to emission."""
    removed, admission, refused, pressure, entries = {}, {}, {}, {}, {}
    with (folder / "events.jsonl").open() as stream:
        for line in stream:
            event = json.loads(line)
            kind, d = event["kind"], event["data"]
            if kind == "snapshot":
                if d["stage"] == "lowered":
                    initial = bodies(folder, d)
                    names = {r["id"]: r["name"] for r in d["routines"]}
                elif d["stage"] == "after-abi-home-elision":
                    for f in d["frames"]:
                        removed[f["routine"]] = [s["home"]["id"] for s in f["slots"] if s["abi_only"]]
                elif d["stage"] == "pre-emission":
                    final = bodies(folder, d)
                    frames = {f["routine"]: f for f in d["frames"]}
                    snapshot = event["id"]
            elif kind == "home-request":
                admission[d["routine"]] = d["cross"]
            elif kind == "compiled-interface":
                entries[d["routine"]] = d["inputs"]
            elif kind == "cross-call-candidate" and d.get("reason"):
                refused[d["routine"]] = d
            elif kind == "source-home-inline" and "competing_homes" in d:
                pressure[d["routine"]] = d
            elif kind == "final-artifact-selection":
                selected = d["snapshot"]
    assert snapshot == selected
    # Match the generated module symbols to the human-readable MADS labels.
    keys = {re.sub(r"^M_(.+)_[0-9A-F]{8}$", r"\1", name.upper()): i for i, name in names.items()}
    assert len(keys) == len(names)
    return dict(keys=keys, names=names, initial=initial, final=final, frames=frames,
                removed=removed, admission=admission, refused=refused, pressure=pressure, entries=entries)


def measure(case, build, digest):
    root = ROOT / build
    folder = root / "O2" / case
    image = (folder / "xex").read_bytes()
    assert sha256(image).hexdigest() == digest
    sizes, data = listing(folder, image)
    with tempfile.TemporaryDirectory() as work:
        trace = Path(work) / "trace"
        command = [root / "actionc-emit", "--profile", "modern", "--backend", "mir6502",
                   *driver.options(case, "O2")[2:],
                   "--trace-mir6502", trace, "--trace-max-bytes", str(256 << 20), "--emit-load"]
        result = subprocess.run(command, env=driver.ENV, check=True, stdout=subprocess.PIPE)
        assert result.stdout == image
        return sizes, data, evidence(trace)


def classify(section, base, candidate):
    key = section.upper().replace(".", "_")
    i = candidate["keys"][key]
    assert i == base["keys"][key]
    name = candidate["names"][i]
    if i in base["removed"]:
        params = base["removed"][i]
        bindings = candidate["frames"][i]["parameter_bindings"]
        assert params and all(any(b["param"] == p and b["placement"].startswith("ZeroPage")
                                  for b in bindings) for p in params)
        return "parameter capture", " ".join(f"p{p}" for p in params)
    if (candidate["admission"][i] == "unqualified operation expansion"
            and not any("ZeroPage(" in op for op in candidate["final"][i])):
        def helpers(trace):
            return [op.split()[1] for op in trace["final"][i] if op.startswith("helper ")]
        calls = helpers(candidate)
        assert calls and calls == helpers(base), (section, calls, helpers(base))
        assert any(" mul " in op for op in candidate["initial"][i])
        assert any("ZeroPage(" in op for op in base["final"][i])
        return "arithmetic", " ".join(calls)
    if name in candidate["refused"]:
        rejection = candidate["refused"][name]
        calls = [int(op.split()[1][1:]) for op in candidate["initial"][i] if op.startswith("call r")]
        assert len(calls) == rejection["call_count"]
        child = calls[rejection["call_index"]]
        assert candidate["entries"][child] is None
        return "callee entry", candidate["names"][child] + " / " + rejection["reason"]
    if name in candidate["pressure"]:
        miss = candidate["pressure"][name]
        return "pool pressure", miss["object"] + " / " + miss["reason"]
    # Reviewed individually against the matched instruction streams.
    return {
        "ARTWORK.EndingGlyph": ("fourth argument", "phase moves from $A3"),
        "MACHINE.Compose": ("fourth argument", "mask high byte stays at $A3"),
        "PLAY.FlexSpring": ("scratch", "spill 72 remains absolute"),
        "PLAY.MoveEnemy": ("scratch", "cursor store to $E7 disappears"),
    }[section]


def audit(case, hashes):
    a, left, base = measure(case, "base", hashes[case, "base"])
    b, right, candidate = measure(case, "candidate", hashes[case, "candidate"])
    assert a.keys() == b.keys() and not candidate["removed"]
    right.subtract(left)
    changed = defaultdict(dict)
    for symbol, count in right.items():
        if count:
            owners = [s for s in a if symbol.startswith(tuple(
                f"{kind}_{s.replace('.', '_')}_" for kind in ("param", "local", "spill")))]
            assert len(owners) == 1, symbol
            changed[owners[0]][symbol] = count
    rows = []
    for section in sorted(a):
        code = b[section] - a[section]
        cells = changed[section]
        storage = sum(cells.values())
        if code or cells:
            group, detail = classify(section, base, candidate)
            rows.append(dict(case=case, section=section, group=group, code=code, storage=storage,
                             net=code + storage, evidence=detail,
                             cells=" ".join(f"{k}({v:+})" for k, v in sorted(cells.items()))))
    assert len(base["removed"]) == sum(r["group"] == "parameter capture" for r in rows)
    assert sum(r["net"] for r in rows) == sum(b.values()) - sum(a.values()) + sum(right.values())
    print(case, *(sum(r[k] for r in rows) for k in ("code", "storage", "net")), flush=True)
    return rows


if __name__ == "__main__":
    with (HERE / "images.csv").open(newline="") as stream:
        hashes = {(r["case"], r["build"]): r["sha256"] for r in csv.DictReader(stream)
                  if r["mode"] == "O2"}
    driver.save("gap", [row for case in driver.CASES for row in audit(case, hashes)])
