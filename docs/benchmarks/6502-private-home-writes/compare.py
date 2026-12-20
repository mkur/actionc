"""Check the two policy-D runs and print the shared measurements as Markdown."""
import json
from pathlib import Path
import re
import sys


def cycles(log):
    rows = re.findall(r"^(Sort2?-(?:cart|standalone)) ([01]) (\d+)$",
                      Path(log).read_text(), re.MULTILINE)
    assert len(rows) == 6, rows
    return {(case, order): int(count) for case, order, count in rows}


def compare(before, after, name):
    def read(root, ext):
        return (Path(root) / "D" / f"{name}.{ext}").read_bytes()

    for ext in ["xex", "output", "json"] + (["entry"] if name.startswith("Sort") else []):
        assert read(before, ext) == read(after, ext), (name, ext)
    report = json.loads(read(after, "json"))
    assert report["policy"] == "D" and report["bytes"] == len(read(after, "xex"))
    # Check every event, including repeated trials, before grouping the homes.
    events = read(after, "events")
    normalized = events
    for reason in (b"unresolved indexed pointer base", b"unproven indexed address preparation"):
        normalized = normalized.replace(b'"reason":"' + reason + b'"',
                                        b'"reason":"unresolved indexed cell writes"')
    assert read(before, "events") == normalized, name
    reasons = {}
    for e in json.loads(events):
        d = e["data"]
        if d.get("routine") != report["routine"]:
            continue
        if e["kind"] == "source-home-inline" and d.get("frame") == "SArgs":
            reasons["SArgs"] = f'{d["bytes"]}-byte frame, {d["reason"]}'
        if e["kind"] != "cross-call-home-ineligible":
            continue
        calls = [d, *d.get("other_blockers", [])]
        labels = []
        for call in calls:
            block = re.search(r"MirBlockId\((\d+)\)", call["site"])[1]
            labels.append(f'{call["callee"]} ({block})')
        key = d["object"]
        reason = ", ".join(labels)
        assert reasons.setdefault(key, reason) == reason
    return report, reasons


def main(before, after, first_log, last_log):
    counts = cycles(first_log)
    assert counts == cycles(last_log)
    print("# Policy D measurements\n")
    print("Both revisions produced the same values. Trial counts cover parameter homes "
          "and cross-call homes. DM1 lists ascending and descending cycles in that order.\n")
    print("| Case | Origin | XEX bytes | Parameter trials | Cross-call trials | Sort cycles |")
    print("| --- | --- | ---: | ---: | ---: | ---: |")
    rows = []
    for case in ("Sort", "Sort2", "TN", "Kal"):
        addresses = {}
        for runtime in ("cart", "standalone"):
            name = f"{case}-{runtime}"
            report, reasons = compare(before, after, name)
            work = report["work"]
            timing = " / ".join(f"{counts[name, str(i)]:,}" for i in
                               range({"Sort": 2, "Sort2": 1}.get(case, 0))) or "—"
            print(f'| {name} | `${report["origin"]:04X}` | {report["bytes"]:,} | '
                  f'{work["parameter_home_trials"]} | {work["cross_call_home_trials"]} | {timing} |')
            for home in report["homes"]:
                obj = home["object"]
                reason = "Resident" if home["address"] < 256 else reasons.get(obj, reasons.get("SArgs"))
                assert reason, (name, obj)
                key = (obj, home["bytes"], reason)
                addresses.setdefault(key, []).append(f'`${home["address"]:04X}`')
        assert len(addresses) == {"Sort": 6, "Sort2": 6, "TN": 8, "Kal": 4}[case]
        for (obj, width, reason), (cart, standalone) in addresses.items():
            rows.append(f'| {case} | `{report["routine"]}.{obj}` | {width} | {cart} | {standalone} | {reason} |')
    print("\n## Scalar homes\n")
    print("Parentheses give the retained MIR block of each blocking call. "
          "The same object appears once per program.\n")
    print("| Case | Object | Bytes | ActionCart | Standalone | Blocking calls or placement |")
    print("| --- | --- | ---: | --- | --- | --- |")
    print("\n".join(rows))


if __name__ == "__main__":
    main(*sys.argv[1:])
