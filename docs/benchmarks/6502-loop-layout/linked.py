"""Measure compiler-generated suite images without applying the historical assembly probes."""
from pathlib import Path
import csv
import re
import subprocess
import sys


def measure(directory, runner):
    entries = []
    for runtime in ("standalone", "cart"):
        obj = directory / "mir6502" / f"bench-{runtime}.xex"
        listing = obj.with_suffix(".asm").read_text()
        for kernel in ("BSORT", "SIEVE1028", "SIEVE1899"):
            pattern = rf"^; ===== PROC BENCH\.{kernel}\.Run \$(\w+)\.\.\$(\w+)"
            [(lo, hi)] = re.findall(pattern, listing, re.M)
            entries.append(f"{runtime}\t{kernel}\t{obj}\t{lo}\t{hi}\n")
    manifest = "".join(entries)
    result = subprocess.run([runner], input=manifest, stdout=subprocess.PIPE, text=True, check=True)
    (directory / "entries.txt").write_text(manifest)
    with (directory / "results.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow("build,kernel,start,bytes,vm_total,vm_local,branch_page_cycles,local_model,"
                        "max_jmp_hits,array_writes,empty_mark_entries".split(","))
        for _, line in zip(entries, result.stdout.splitlines(), strict=True):
            writer.writerow(line.split(",")[:-1])


if __name__ == "__main__":
    measure(Path(sys.argv[1]), Path(sys.argv[2]))
