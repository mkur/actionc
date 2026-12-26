"""Reassemble whole images and exercise the TN workload against the moved symbols."""
from hashlib import sha256
import os
import re
import subprocess

from listings import images, modes, parse, save, trial, work


def assemble(stem, text, newline):
    asm, xex, lab = [stem.with_suffix("." + ext) for ext in ("asm", "xex", "lab")]
    asm.write_bytes(text.replace("\n", newline).encode())
    xex.unlink(missing_ok=True)
    subprocess.run(["mads", asm, "-s", "-o:"+str(xex), "-t:"+str(lab)], check=True)
    labels = {key: int(value, 16) for value, key in re.findall(
        r"^00\s+([A-F0-9]{4})\s+(\S+)", lab.read_text(), re.M)}
    return xex.read_bytes(), labels


def run(stem, text, labels):
    # The TN oracles use the start PC from the header and data addresses
    # from the listing. All inline data precedes the modified code.
    def update(m):
        return f"{m[1]}${labels[m[3].upper()]:04X}{m[2]}{m[3]}:"
    text = re.sub(r"^(; ===== PROC \S+ )\$\w+(\.\..+\n)(proc_\w+):", update, text, flags=re.M)
    stem.with_suffix(".asm").write_text(text)
    with stem.with_suffix(".log").open("wb") as out:
        subprocess.run([work / "measure", stem], stdout=out, stderr=out, check=True,
                       env={**os.environ, "ACTIONC_TN_HOME_CYCLES": "1"})
    metrics = re.findall(r"(?:64 files|peak stack|SwapWin|Copy) (\d+)", stem.with_suffix(".log").read_text())
    assert len(metrics) == 6 and metrics[2] == metrics[3]
    return [*metrics[:3], *metrics[4:]]


def measure(path, mode):
    name = path.stem
    tn = name.startswith("tn")
    control = path.with_suffix(".xex").read_bytes()
    source = path.read_text().replace("\r\n", "\n")
    text, saved, helpers = trial(source, mode)
    assert (text, saved, helpers) == trial(source.replace("\n", "\r\n"), mode)
    if mode != "base" and not saved:
        return
    stem = work / mode / name
    stem.parent.mkdir(exist_ok=True)
    # Deferred storage follows the loaded segment. Move all such equates.
    text, moved = re.subn(r" = ACTIONC_ORIGIN \+ \$([\dA-F]{4})",
                           lambda m: f" = ACTIONC_ORIGIN + ${int(m[1],16)-saved:04X}", text)
    if tn:
        assert moved == 9
    data, labels = assemble(stem, text, "\n")
    assert (data, labels) == assemble(stem, text, "\r\n")
    assert data[-6:-2] == bytes.fromhex("e202e302") and len(data) == len(control) - saved
    assert saved or control == data
    origin = int.from_bytes(data[2:4], "little")
    assert len(data) == int.from_bytes(data[4:6], "little") - origin + 13
    entry = int.from_bytes(data[-2:], "little")
    assert entry == labels["PROC_NAVINIT" if tn else "PROC_MAIN"]
    for target, base, variant in helpers:
        leaves.append([name, mode, variant, f"{labels[target.upper()]:04X}", base,
                       f"{labels[base.upper()]:04X}" if base else ""])
    if tn:
        buf = labels["GLOBAL_BUFFER"] - origin + 6
        arena = int.from_bytes(data[buf:buf+2], "little")
        assert arena == int.from_bytes(control[buf:buf+2], "little") - saved
        timings.append([name, mode, f"{arena:04X}", *run(stem, text, labels)])
    trials.append([name, mode, len(data), saved, sha256(data).hexdigest()])


leaves, trials, timings = [], [], []
for path in sorted(images.glob("*.asm")):
    if parse(path.read_text()):
        for mode in modes:
            measure(path, mode)
save("trials.csv", "case mode bytes saved sha256", trials)
save("timings.csv", "case mode arena panel64 peak_stack swap copy256 copy512", timings)
save("leaves.csv", "case mode kind entry base cell", leaves)
