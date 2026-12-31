"""Measure standalone helper calls in isolation with the two qualified builds."""
import json
from pathlib import Path
import subprocess
import tempfile

from audit_gap import ROOT, arithmetic_gap, driver, evidence, helpers, listing


SOURCE = """CARD w=$700,v=$702,out=$704,answer=$706
BYTE a=$710,b=$711
INT x=$720,y=$722,s=$724
LONGCARD m=$730,n=$734,wide=$738
LONGINT u=$740,t=$744,big=$748
CARD FUNC Hold(CARD keep)
  {statement}
  RETURN(keep+1)
PROC Main()
  answer=Hold(w)
RETURN
"""
STATEMENTS = (
    "out=a*b", "out=w*v", "out=w LSH b", "out=w RSH b", "out=w RSH 5",
    "s=x/y", "s=x MOD y", "out=w/v", "out=w MOD v",
    "out=a/b", "out=a MOD b", "out=w/b", "out=w MOD b",
    "wide=m*n", "wide=m LSH b", "wide=m RSH b",
    "big=u/t", "big=u MOD t", "wide=m/n", "wide=m MOD n",
)
CONTROLS = ("out=w RSH 2", "out=w/8")


def compile_probe(build, source, root=ROOT):
    compiler = root / build
    folder = source.parent / build
    folder.mkdir()
    trace = folder / "trace"
    options = ["--runtime", "standalone", "--origin", "0x3000", "-O2", source]
    subprocess.run([compiler / "actionc", "--mode", "mir6502", *options,
                    "--listing", folder / "ranges.asm", "-o", folder / "xex"],
                   check=True, env=driver.ENV, capture_output=True)
    image = (folder / "xex").read_bytes()
    replay = subprocess.run([compiler / "actionc-emit", "--profile", "modern", "--backend",
                             "mir6502", *options, "--trace-mir6502", trace, "--emit-load"],
                            check=True, env=driver.ENV, capture_output=True)
    assert replay.stdout == image
    sizes, cells = listing(folder, image)
    facts = evidence(trace)
    facts["work"] = json.loads((trace / "manifest.json").read_text())["work"]
    return facts, sizes, cells


def probe(statement, newline="\n"):
    with tempfile.TemporaryDirectory() as work:
        source = Path(work) / "probe.act"
        source.write_bytes(SOURCE.format(statement=statement).replace("\n", newline).encode())
        base, left, before = compile_probe("base", source)
        candidate, right, after = compile_probe("candidate", source)
    i = candidate["keys"]["HOLD"]
    assert i == base["keys"]["HOLD"]
    calls = helpers(candidate["final"][i])
    assert calls == helpers(base["final"][i])
    code = right.pop("Hold") - left.pop("Hold")
    assert left == right
    after.subtract(before)
    storage = after.pop("param_Hold_keep", 0)
    assert not any(after.values())
    if statement in CONTROLS:
        assert not calls and not arithmetic_gap(i, base, candidate)
    else:
        assert len(calls) == 1 and arithmetic_gap(i, base, candidate), statement
    return dict(statement=statement, helper=" ".join(calls) or "none",
                admission=candidate["admission"][i] or "accepted",
                code=code, storage=storage, net=code + storage)


if __name__ == "__main__":
    driver.save("helper-probes", [probe(s) for s in STATEMENTS + CONTROLS])
