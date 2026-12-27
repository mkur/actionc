"""Reassemble whole images and check the measured paths against projected cycle changes."""

import json
import re
from multiprocessing import Pool

from audit import Image, assemble, encode, save, work
from measure import run

# Independent trials. Use the original addresses as keys.
samples = {
    ("full-standalone", "gap", 0x30FE, 2): ("SIEVE1899",),
    ("full-standalone", "swap", 0x312E, 0): ("SIEVE1899", "BSORT"),
    ("bench-standalone", "swap", 0x3015, 0): ("SIEVE1899", "BSORT"),
    ("bench-standalone", "gap", 0x2FE5, 27): ("SIEVE1899", "GUESSING"),
    ("full-cart", "gap", 0x30F8, 8): ("BSORT", "GUESSING"),
    ("bench-cart", "swap", 0x2F12, 0): ("SIEVE1028", "SIEVE1899"),
    ("nongraphics-cart", "swap", 0x251E, 0): ("COUNTDOWN_FOR", "COUNTDOWN_WHILE"),
    ("lander-cart", "swap", 0x342B, 0): ("LANDER.BlitXor",),
    ("bobs-standalone", "swap", 0x8688, 0): (
        "UNLIMITED_BOBS.BuildShiftedBobs",
        "UNLIMITED_BOBS.BuildDisplayLists",
    ),
    ("plasma-cart", "swap", 0x3112, 0): ("PLASMA.FillPage", "PLASMA.BuildDLists"),
}


def project(im, shift, k, origin):
    data = bytearray([0xEA]) * (len(im.xex) - 12 + k)
    for x, v in enumerate(im.xex[6:-6], im.base):
        data[shift(x) - im.base] = v
    for src, t, add, kind in im.fix:
        new = shift(src) - im.base
        value = encode(kind, shift(t) - im.base + add, new, origin)
        data[new : new + len(value)] = value
    entry = shift(int.from_bytes(im.xex[-2:], "little")) - im.base + origin
    return (
        b"\xff\xff"
        + origin.to_bytes(2, "little")
        + (origin + len(data) - 1).to_bytes(2, "little")
        + data
        + im.xex[-6:-2]
        + entry.to_bytes(2, "little")
    )


def edit(text, im, mode, i, cut, k):
    source = text.replace("\r\n", "\n")
    if mode == "swap":

        def span(j):
            lo, hi, name = im.procs[j]
            a = source.index(f"; ===== PROC {name} ${lo:04X}..${hi:04X} =====")
            end = f"; ===== END PROC {name} =====\n"
            return a, source.index(end, a) + len(end)

        a, b = span(i)
        mid, c = span(i + 1)
        assert b == mid
        return source[:a] + source[b:c] + source[a:b] + source[c:]
    assert mode == "gap" and cut in im.gaps
    # Leave all labels on their original instructions, after the padding.
    [pos] = [
        m.end()
        for m in re.finditer(rf"^        JMP[.]A .*; \${cut - 3:04X}: .*\n", source, re.MULTILINE)
    ]
    return source[:pos] + "        NOP\n" * k + source[pos:]


def execute(job):
    key, name, data, start, end, before, predicted, taken, *listing = job
    cycles, events = run(data, name, start, end, *listing)
    assert events == taken and cycles == predicted, (key, name, cycles, predicted)
    print(key, name, before - cycles, flush=True)
    return (*key, name, before, cycles, before - cycles)


def main():
    profiles = json.loads((work / "profiles.json").read_text())
    jobs, builds = [], []
    for path in sorted((work / "probe").glob("*.json")):
        im = Image(path)
        owners = {r["proc"]: r for r in profiles if r["case"] == im.case}
        for mode, i, cut, k, shift in im.trials():
            key = (im.case, mode, cut, k)
            if key not in samples:
                continue
            gone, extra = im.move(shift)
            src = edit(im.text, im, mode, i, cut, k)
            assert src == edit(im.text.replace("\n", "\r\n"), im, mode, i, cut, k)
            for origin in [im.base + 512, im.base]:
                text = src.replace(
                    f"ACTIONC_ORIGIN = ${im.base:04X}", f"ACTIONC_ORIGIN = ${origin:04X}"
                )
                expected = project(im, shift, k, origin)
                data, labels = assemble(work / "trial", text, "\n")
                assert (data, labels) == assemble(work / "trial", text, "\r\n")
                assert data == expected, (
                    key,
                    origin,
                    len(data),
                    len(expected),
                    [
                        (hex(p - 6 + origin), a, b)
                        for p, (a, b) in enumerate(zip(data, expected))
                        if a != b
                    ][:6],
                )
            builds.append(key)
            for proc in samples[key]:
                name = proc if "." in proc else f"BENCH.{proc}.Run"
                row = owners[name]
                lo, hi, _ = next(p for p in im.procs if p[2] == name)
                hits = {int(p): v for p, v in row["taken"].items()}
                saved = sum(hits.get(p, 0) for p in gone) - sum(hits.get(p, 0) for p in extra)
                jobs.append(
                    (
                        (im.case, mode, f"{cut:04X}", k),
                        name,
                        data,
                        shift(lo),
                        shift(hi - 1) + 1,
                        row["cycles"],
                        row["cycles"] - saved,
                        {shift(p): v for p, v in hits.items()},
                    )
                )
    assert set(builds) == samples.keys()
    with Pool(4) as pool:
        results = pool.map(execute, jobs, chunksize=1)
    save("linked.csv", "case mode cut bytes procedure before after saved", results)


if __name__ == "__main__":
    assert __debug__
    main()
