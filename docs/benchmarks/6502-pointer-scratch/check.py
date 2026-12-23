"""Exercise Boing and read the last copied byte through two physical aliases."""
import argparse
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "6502-codegen-refresh"))
from calls import call


def fixed_row(text):
    text = text.replace("\r\n", "\n")
    start = text.index("  BYTE row, col\n", text.index("PROC Blit("))
    end = text.index("PROC WaitFrame()", start)
    return text[:start] + """  BYTE col
  dest=$70FF
  source=$74FE
  FOR col=0 TO FW-1 DO
    dest(col)=source(col)
  OD
RETURN

""" + text[end:]


def observer(declaration, read):
    return f"""BYTE result=$900
{declaration}
PROC Copy(BYTE POINTER dest, src)
  BYTE i
  dest=$50FF src=$54FE
  FOR i=0 TO 11 DO
    dest(i)=src(i)
  OD
RETURN
PROC Main()
  Copy($50FF,$54FE)
  {read}
RETURN
"""


def counters(listing):
    return {name: int(address, 16) for name, address in re.findall(
        r"^; ===== DATA BOING\.Blit\.(row|col) \$([0-9A-Fa-f]+) =====$",
        listing.replace("\r\n", "\n"), re.M)}


def check(compiler, root, name, source, runtime):
    case = f"{name}-{runtime}"
    stem = root / case
    image = stem.with_suffix(".xex")
    subprocess.run([compiler, "--mode", "mir6502", "--origin", "0x3000",
                    "--runtime", runtime, "--listing", stem.with_suffix(".asm"),
                    "-o", image, source], check=True)
    full = name == "boing"
    observed = name in ("fixed", "numeric")
    proc = "Main" if observed else "BOING.Blit"
    if full:
        dest, src = 0x90FE, 0x70FF
    elif observed:
        dest, src = 0x50FF, 0x54FE
    else:
        dest, src = 0x70FF, 0x74FE
    rows = 52 if full else 1
    payload = bytes((17 * i + 3) & 255 for i in range(12 * rows))
    expected = bytearray([0x39] * (40 * rows + 2))

    def setup(ram):
        ram[dest - 1:dest - 1 + len(expected)] = expected
        ram[src:src + len(payload)] = payload

    args = bytes(4) if observed else struct.pack("<HH", dest, src)
    ram, cpu, size = call(root, case, proc, args, setup)
    for row in range(rows):
        at = 1 + 40 * row
        expected[at:at + 12] = payload[row * 12:row * 12 + 12]
    assert ram[dest - 1:dest - 1 + len(expected)] == expected, case
    assert ram[src:src + len(payload)] == payload, case
    if full:
        listing = stem.with_suffix(".asm").read_bytes().decode().replace("\r\n", "\n")
        homes = counters(listing)
        assert homes == counters(listing.replace("\n", "\r\n"))
        assert ram[homes["row"]] == 53 and ram[homes["col"]] == 12, case
    # Both aliases name the final byte of the destination, $50FF + 11.
    if observed:
        assert ram[0x900] == payload[-1], (case, ram[0x900], payload[-1])
    result = f"${ram[0x900]:02X}" if observed else "-"
    print(case, proc, image.stat().st_size, size, cpu.processorCycles, result, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, default=Path("target/release/actionc"))
    args = parser.parse_args()
    if not __debug__:
        parser.error("enable Python assertions")
    sample = Path("samples/reaction/boing.act")
    text = sample.read_bytes().decode().replace("\r\n", "\n")
    row = fixed_row(text)
    assert row == fixed_row(text.replace("\n", "\r\n"))
    controls = {
        "row": row,
        "fixed": observer("BYTE lastByte=$510A", "result=lastByte"),
        "numeric": observer("BYTE POINTER q", "q=$510A result=q^"),
    }
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        sources = {"boing": sample}
        for name, body in controls.items():
            path = root / f"{name}.act"
            path.write_bytes(body.encode())
            sources[name] = path
        print("case procedure xex_bytes procedure_bytes cycles result")
        for name, source in sources.items():
            for runtime in ("cart", "standalone"):
                check(args.compiler, root, name, source, runtime)


if __name__ == "__main__":
    main()
