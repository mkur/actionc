"""Cross-check the typed control sites with final call counts by routine and read order."""
from collections import Counter
import csv
import json
from listings import save, work

rows = []
found = Counter()
for log in sorted((work / "probe").glob("*.log")):
    seen = set()
    for line in log.read_text().splitlines():
        if not line.startswith("WORD "):
            continue
        r = json.loads(line[5:])
        key = (log.stem, r["routine"], r["block"], r["op"])
        assert key not in seen
        seen.add(key)
        kind = "high" if r["high"] else "low" if r["low"] else "other"
        stores = None
        if r["state"] in ("prior", "later"):
            assert r["pair"] == 0xac
            code = bytes(r["bytes"])
            if kind == "high":
                assert code.startswith(bytes.fromhex("c8 b1 ac aa 88 b1 ac"))
            elif kind == "low":
                assert code[:2] == bytes.fromhex("b1 ac")
                pc, stores = 2, 0
                while code[pc] in (0x85, 0x8d):
                    stores += 1
                    pc += 2 if code[pc] == 0x85 else 3
                assert 1 <= stores <= 2 and code[pc:pc+3] == bytes.fromhex("c8 b1 ac")
                assert r["next"].count("LoadIndirect") == 2
            else:
                assert "StoreIndirect" in r["next"]
                kind = "write"
            found[(*key[:2], kind, stores)] += 1
        rows.append([*key, r["global"], r["state"], kind, stores])
with (work / "sites.csv").open() as stream:
    expected = Counter((s["case"], s["routine"], s["kind"],
                        len(s["intervening_stores"].split(" / ")) if s["kind"] == "low" else None)
                       for s in csv.DictReader(stream))
assert expected == found and found.total() == 86
assert len(rows) == 224
save("mir.csv", "case routine block op symbol state kind stores", rows)
