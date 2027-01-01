"""Evaluate skip rules on measured trials and compare a candidate with its reference."""
import sys
from pathlib import Path

from collect import read, write


def evaluate(rows):
    measured = [r for r in rows if int(r["cores"]) and r["requested"] == "False"
                and int(r["predicted"] or 0) > 0]
    single = [r for r in measured if r["sites"] == "1" and r["inputs"] == "CapturedLocal"
              and r["results"] == "Byte" and r["last"] == "False" and not r["linked"]
              and r["planned"] == r["form"]]
    values = [r for r in single if r["form"] == "value"]
    branches = [r for r in single if r["form"] == "boolean" and r["omitted"] == "0"]
    chosen = [r for r in single if r["candidate"] == "True"]
    for label, proposals in [
        ("Positive", measured), ("Value", values), ("Boolean, all writes", branches),
        ("Selected, >=3", [r for r in chosen if int(r["predicted"]) >= 3]),
        ("Selected, >=2", [r for r in chosen if int(r["predicted"]) >= 2]),
    ]:
        missed = [r for r in proposals if r["outcome"] == "applied"]
        print(label, sum(int(r["cores"]) for r in proposals), "core runs,",
              len(missed), "missed", [(r["case"], r["layout"], r["bytes"]) for r in missed])


def compare(before, after):
    def keyed(path, file, keys):
        rows = read(path / file)
        index = {tuple(r[k] for k in keys): r for r in rows}
        assert len(rows) == len(index)
        return index

    def pairs(file, *keys):
        a, b = [keyed(p, file, keys) for p in (before, after)]
        assert list(a) == list(b)
        for key in a:
            yield key, a[key], b[key]

    saved = 0
    for key, a, b in pairs("groups.csv", "case", "layout", "attempt", "group", "caller", "callee"):
        if b["outcome"] == "declined-size-prediction":
            assert a["outcome"] != "applied" and int(a["cores"]) > 0, (key, a)
            assert b["cores"] == "0" and not any(b[k] for k in ("bytes", "extent", "timing"))
            saved += int(a["cores"])
        else:
            assert a == b, (key, a, b)
    results = []
    for key, a, b in pairs("images.csv", "case"):
        assert all(a[k] == b[k] for k in ("size", "end", "sha256", "diagnostics", "emissions")), key
        for k in ("cores", "candidates"):
            assert int(b[k]) <= int(a[k]), (key, k)
        results.append(dict(case=a["case"], cores=a["cores"], new_cores=b["cores"],
                            candidates=a["candidates"], new_candidates=b["candidates"],
                            emissions=b["emissions"], size=b["size"], end=b["end"]))
    assert saved == sum(int(r["cores"]) - int(r["new_cores"]) for r in results)
    print(len(results), "identical images,", saved, "avoided core runs")
    write(after / "comparison.csv", results)


if __name__ == "__main__":
    evaluate(read(Path(sys.argv[1]) / "groups.csv"))
    if len(sys.argv) > 2:
        compare(*map(Path, sys.argv[1:]))
