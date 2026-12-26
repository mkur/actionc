"""Count the same high-byte-first reads before ConvertRow. Validate against archived hashes."""
from collect_images import matrix, previous, options
from listings import parse, save, work
from hashlib import sha256
from concurrent.futures import ThreadPoolExecutor
import subprocess


def compare(row):
    name = row["case"]
    path = work / "before" / name
    subprocess.run([work / "cargo/release/actionc", "--mode", "mir6502", *options(row, "Os"),
                    "--listing", path.with_suffix(".asm"), "-o", path.with_suffix(".xex"),
                    work / "before" / row["source"]], check=True)
    data = path.with_suffix(".xex").read_bytes()
    assert sha256(data).hexdigest() == previous[name]
    return [[name, len(data), base, len(sites), sum(kind == "high" for _, _, kind, _ in sites)]
            for _, base, _, sites in parse(path.with_suffix(".asm").read_text()).values()]


with ThreadPoolExecutor(4) as pool:
    rows = pool.map(compare, [r for r in matrix if r["case"].startswith(("tn-", "tndbg-"))])
    save("before.csv", "case bytes base sites high", [row for group in rows for row in group])
