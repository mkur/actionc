"""Combine independent adjacent swaps without using measured frequencies."""

import json
from hashlib import sha256
from multiprocessing import Pool

from audit import Image, assemble, save, work
from verify import edit, execute, project


def main():
    profiles = json.loads((work / "profiles.json").read_text())
    rows, jobs = [], []
    singles = 0
    for path in sorted((work / "probe").glob("*.json")):
        im = Image(path)
        proposals = []
        loops = {pc for pc in im.old if im.branch[pc] < pc and im.kind(pc) in ("latch", "continue")}
        for mode, i, cut, k, shift in im.trials():
            if mode != "swap":
                continue
            delta = im.move(shift)
            if delta is None or not delta[0] or delta[1]:
                continue
            gone = delta[0]
            text = edit(im.text, im, mode, i, cut, k)
            assert assemble(work / "single", text, "\n")[0] == project(im, shift, 0, im.base)
            singles += 1
            if gone & loops:
                proposals.append((-len(gone & loops), -len(gone), i, cut, shift))

        chosen, used = [], set()
        text = im.text
        for _, _, i, cut, shift in sorted(proposals):
            if {i, i + 1} & used:
                continue
            chosen.append((cut, shift))
            used.update([i, i + 1])
            text = edit(text, im, "swap", i, cut, 0)
        if not chosen:
            continue

        def final(addr, chosen=chosen):
            for _, move in chosen:
                addr = move(addr)
            return addr

        gone, added = im.move(final)
        assert not added and gone & loops
        for origin in [im.base + 512, im.base]:
            listing = text.replace(
                f"ACTIONC_ORIGIN = ${im.base:04X}", f"ACTIONC_ORIGIN = ${origin:04X}"
            )
            data, labels = assemble(work / "group", listing, "\n")
            assert (data, labels) == assemble(work / "group", listing, "\r\n")
            assert data == project(im, final, 0, origin)
        cuts = " ".join(f"{p:04X}" for p, _ in sorted(chosen))
        rows.append(
            (im.case, cuts, len(chosen), len(gone & loops), len(gone), sha256(data).hexdigest())
        )
        for row in profiles:
            if row["case"] != im.case:
                continue
            name = row["proc"]
            lo, hi, _ = next(p for p in im.procs if p[2] == name)
            hits = {int(p): v for p, v in row["taken"].items()}
            if final(lo) == lo and all(final(p) == p for p in hits):
                continue
            saved = sum(hits.get(p, 0) for p in gone)
            jobs.append(
                (
                    (im.case, cuts),
                    name,
                    data,
                    final(lo),
                    final(hi - 1) + 1,
                    row["cycles"],
                    row["cycles"] - saved,
                    {final(p): v for p, v in hits.items()},
                    text,
                )
            )
    print("Individually assembled", singles)
    save("groups.csv", "case cuts swaps loops removed sha256", rows)
    with Pool(4) as pool:
        results = pool.map(execute, jobs, chunksize=1)
    save("grouped-cycles.csv", "case cuts procedure before after saved", results)


if __name__ == "__main__":
    assert __debug__
    main()
