"""Run the four TN workloads on shifted XEXs, with fresh addresses for VM hooks."""

import subprocess
import sys
from copy import copy
from pathlib import Path

sys.path.append("docs/benchmarks/6502-address-across-calls")
from collect import matrix, options
from verify import Image, save, work

# The verification module loads the archived relocation helpers.
# isort: split
from trial import link, project

link.timings = []
(work / "shifted").mkdir(exist_ok=True)
for row in sorted(matrix, key=lambda r: r["case"]):
    name = row["case"]
    if not name.startswith(("tn-", "tndbg-")):
        continue
    im = Image(name)
    other = copy(im)
    other.origin += 512
    other.xex = project(im, (), other.origin)
    stem = work / "shifted" / name
    flags = options(dict(row, origin=hex(other.origin)), "Os")
    subprocess.run(
        [
            Path(sys.argv[2]) / "actionc",
            "--mode",
            "mir6502",
            *flags,
            "--listing",
            stem.with_suffix(".asm"),
            "-o",
            stem.with_suffix(".xex"),
            row["source"],
        ],
        check=True,
        stderr=subprocess.PIPE,
    )
    source = stem.with_suffix(".asm").read_text()
    expected = stem.with_suffix(".xex").read_bytes()
    native = (work / "final-images" / name).with_suffix(".asm").read_text()
    listing = native.replace(
        f"ACTIONC_ORIGIN = ${im.origin:04X}", f"ACTIONC_ORIGIN = ${other.origin:04X}"
    )
    data, labels = link.assemble(stem, listing, "\r\n")
    assert expected == data
    link.run_tn(stem, source, labels, other, "shifted", len(im.xex) - len(data))
    print(name, flush=True)
save(
    "shifted.csv",
    "case mode arena panel64 peak_stack swap copy256 copy512",
    link.timings,
)
