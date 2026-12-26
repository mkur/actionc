"""Supplement the linked benchmark cases with a source-tree NIR survey."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys

work = Path(sys.argv[1]).resolve()
tree = work / "tree"
sources = sorted(p.relative_to(tree) for root in ("samples", "fixtures/runtime")
                 for p in (tree / root).rglob("*")
                 if p.suffix.lower() in {".act", ".dm1", ".dm2", ".dem"} and p.is_file()
                 and "amiga" not in p.parts and "action-runtime" not in p.parts)


def screen(source):
    args = [work / "base/actionc-emit", "--profile", "modern", "--backend",
            "mir6502", "--runtime", "cart", "--emit-optimized-nir"]
    if str(source).startswith("samples/mr-robot/"):
        args += ["--module-path", "samples/mr-robot/practice"]
    for folder in ("samples/benchmarks", "samples/vbxe", "samples/graphics/mandelbrot"):
        args += ["--module-path", folder]
    result = subprocess.run([*args, source], cwd=tree, capture_output=True)
    assert result.returncode in (0, 1, 2), source
    out = work / "screen" / source
    out.parent.mkdir(exist_ok=True, parents=True)
    out.with_name(out.name + (".nir" if result.returncode else ".err")).unlink(missing_ok=True)
    out.with_name(out.name + (".err" if result.returncode else ".nir")).write_bytes(
        result.stderr if result.returncode else result.stdout)
    return int(result.returncode == 0)


with ThreadPoolExecutor(4) as pool:
    print(sum(pool.map(screen, sources)), "optimized NIR dumps from", len(sources), "entry attempts")
