"""Reassemble fixed-corpus listing probes and compare native routines in actionc-vm."""
from pathlib import Path
import csv
import hashlib
import re
import subprocess
import sys

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / "6502-codegen-refresh"))
import trials

kernels = ("BSORT", "SIEVE1028", "SIEVE1899")


def one(pattern, change, text):
    result, count = re.subn(pattern, change, text, flags=re.MULTILINE)
    assert count == 1, (pattern, count)
    return result


def rotate(text, kernel, scan=False, entered=False):
    """Place the original header after the update. Keep its entry edge by default."""
    if scan:
        if kernel == "SIEVE1899":
            # The outer guard can no longer reach its exit. Charge for the long branch.
            text = one("^        BCC loc_BENCH_SIEVE1899_Run_3 .*",
                       "        JCC loc_BENCH_SIEVE1899_Run_3", text)
        head, body = {"SIEVE1028": (4, 5), "SIEVE1899": (2, 5)}[kernel]
    else:
        head, body = {"BSORT": (3, None), "SIEVE1028": (10, 12), "SIEVE1899": (6, 9)}[kernel]
    prefix = f"loc_BENCH_{kernel}_Run_"
    test = prefix + str(head)
    jump = f"        JMP.A {test}"
    before, rest = text.split(test + ":\n")
    region, after = re.split("^" + jump + r" .*\n", rest, flags=re.MULTILINE)
    if kernel == "BSORT":
        assert not scan
        cmp, branch, code = region.split("\n", 2)
        assert "CPX #$FE" in cmp and f"BCS {prefix}5 " in branch
        header = trials.instructions("CPX #$FE", "BCC audit_body")
        code = "audit_body:\n" + code
    else:
        assert not entered
        label = f"{prefix}{body}:\n"
        header, code = region.split(label)
        assert f"BCS {prefix}{body} " in header
        code = label + code
    return before + ("" if entered else jump + "\n") + code + test + ":\n" + header + after


def reuse(text):
    return one(r"(^        BCS loc_BENCH_BSORT_Run_4 .*\n)        LDA.A \$8001,X .*\n", r"\1", text)


def prep(text, kernel, hoist=True):
    """Separate upper bound for these fixed arrays. Hoist pointer low and reuse Y."""
    head, body = {"SIEVE1028": (10, 12), "SIEVE1899": (6, 9)}[kernel]
    prefix = f"loc_BENCH_{kernel}_Run_"
    if hoist:
        text = one(f"^{prefix}{head}:\n", trials.instructions("LDA #$00", "STA.Z $AC") + r"\g<0>", text)
    before, loop = text.split(f"{prefix}{body}:\n")
    loop, after = loop.split(f"; ===== END PROC BENCH.{kernel}.Run")
    low = loop.splitlines()[0].split()[1]
    if hoist:
        loop = one(r"^        LDA #\$00 .*\n        STA.Z \$AC .*\n", "", loop)
    else:
        loop = one(r"(^        STA.Z \$AC .*\n)        LDA #\$00 .*\n", r"\1", loop)
    loop = one(r"(^        STA \(\$AC\),Y .*\n)        LDA.Z " + re.escape(low) + " .*\n",
               r"\1" + trials.instructions("TYA"), loop)
    return before + f"{prefix}{body}:\n" + loop + f"; ===== END PROC BENCH.{kernel}.Run" + after


def probes(src, kernel):
    yield "layout", rotate(src, kernel)
    if kernel == "BSORT":
        yield "entered", rotate(src, kernel, entered=True)
        yield "reuse", reuse(src)
        yield "both", rotate(reuse(src), kernel, entered=True)
    else:
        yield "scan", rotate(src, kernel, scan=True)
        yield "local", prep(src, kernel, hoist=False)
        yield "prep", prep(src, kernel)
        yield "both", rotate(prep(src, kernel), kernel)


def entries(out):
    def entry(build, k, obj, bounds):
        return f"{build}\t{k}\t{obj}\t{bounds[0]}\t{bounds[1]}\n"

    assert (out / "Os/loops.xex").read_bytes() == (out / "O3/loops.xex").read_bytes()
    native = (out / "Os/loops.map").read_text()
    labels = {p[2]: p[1] for p in map(str.split, (out / "mp/loops.lab").read_text().splitlines())
              if len(p) == 3}
    for k in kernels:
        start, end = re.findall(r"^(\w+) - (\w+) : " + k.lower() + ", NATIVE_CODE:code", native, re.M)[0]
        yield entry("oscar", k, out / "Os/loops.xex", (start, end))
        name = "MAIN." + k
        yield entry("mp", k, out / "mp/loops.xex",
                    (labels[name], f"{int(labels[name + '.@EXIT'], 16) + 1:04X}"))

    trials.out, trials.base = out, out / "mir"
    with (here.parent / "6502-constant-scaling/images.csv").open(newline="") as f:
        hashes = {r["case"]: r["final_sha256"] for r in csv.DictReader(f)}
    for rt in ("standalone", "cart"):
        case = "bench-" + rt
        original = trials.base / (case + ".xex")
        assert hashlib.sha256(original.read_bytes()).hexdigest() == hashes[case]
        src = original.with_suffix(".asm").read_text()
        trials.assemble(case, "control", src)
        for k in kernels:
            def bounds(asm):
                return re.findall(r"^; ===== PROC BENCH\." + k + r"\.Run \$(\w+)\.\.\$(\w+)", asm, re.M)[0]
            yield entry(rt, k, original, bounds(src))
            for variant, asm in probes(src, k):
                folder = k + "-" + variant
                trials.assemble(case, folder, asm)
                obj = out / folder / original.name
                yield entry(rt + "-" + variant, k, obj, bounds(obj.with_suffix(".asm").read_text()))


def main(out):
    manifest = "".join(entries(out))
    (out / "entries.txt").write_text(manifest)
    data = subprocess.run([out / "measure"], input=manifest, capture_output=True, text=True)
    if data.returncode:
        print(data.stderr, file=sys.stderr)
        raise SystemExit(f"Failure at {manifest.splitlines()[len(data.stdout.splitlines())]}")
    assert len(data.stdout.splitlines()) == len(manifest.splitlines())
    base = {}
    with (out / "results.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow("build,kernel,start,bytes,vm_total,vm_local,branch_page_cycles,local_model,"
                        "max_jmp_hits,array_writes,empty_mark_entries,min_saved,max_saved".split(","))
        for line in data.stdout.splitlines():
            *row, penalties = line.split(",")
            build, kernel = row[:2]
            rt, _, variant = build.partition("-")
            costs = [int(row[5]) + int(p) for p in penalties.split()]
            assert len(costs) == 256 and costs[0] == int(row[7])
            if not variant:
                base[rt, kernel] = costs
                writer.writerow(row + ["", ""])
            else:
                saved = [a-b for a, b in zip(base[rt, kernel], costs)]
                writer.writerow(row + [min(saved), max(saved)])


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run without -O")
    main(Path(sys.argv[1]))
