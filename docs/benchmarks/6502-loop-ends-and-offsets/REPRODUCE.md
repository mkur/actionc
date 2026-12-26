# Reproducing the loop and index audit

Run from the root of a repository containing the [report](README.md)
and commit `a746c6e3`. The measurements used macOS arm64, Rust 1.99.0,
Python 3.15.3 with assertions enabled, py65 1.2.0 and MADS 2.1.8 on
`PATH`. Use a fresh scratch directory. The capture script instruments
three files only in the archive and restores their original bytes after
the build. Local compiler or sample edits stay outside the measurement.

```sh
set -eu
D="$PWD/docs/benchmarks/6502-loop-ends-and-offsets"
W=$(mktemp -d)
W=$(cd "$W" && pwd -P)
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
mkdir "$W/tree"
git archive a746c6e3 | tar -xf - -C "$W/tree"
cd "$W/tree"
python3 -m venv "$W/py"
"$W/py/bin/python" -m pip install py65==1.2.0
python3 "$D/capture.py" "$W"
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
python3 docs/benchmarks/6502-branch-destinations/workload.py "$W"
python3 "$D/inventory.py" "$W"
python3 "$D/trial.py" "$W"
"$W/py/bin/python" "$D/check.py" "$W"
for name in images loops compares indices artifacts cpu timings
do
    diff -u "$D/$name.csv" "$W/$name.csv"
done
```

## Reading the results

[Capture](capture.py) uses the [existing matrix](../6502-address-across-calls/collect.py),
[focused sources](../6502-address-across-calls/focused.py) and
[observation hook](../6502-branch-destinations/probe.rs). All 62
SHA-256 digests must match [production](../6502-branch-destinations/release/production.csv).
The hook records selected blocks, typed operation descriptions,
physical operation spans, outline ownership, terminators, relocations
and liveness. It uses known callees and conservatively treats A, X
and Y as return inputs unless the routine declares a void result.

[Inventory](inventory.py) correlates MIR and physical code. Its checks
on Rust debug text and opcode sequences are specific to the archived
revision. They are audit assertions. Production selection should use
typed MIR, CFG and effect queries. The three inventories use hexadecimal
control PCs. Block IDs are routine-local. Printed operands can refer to
the first of several labels sharing a home.

* [Loops](loops.csv) records the signed distance from the replacement
  branch end, original guard, update, successor liveness, carry decision
  and possible alternative. `entry` excludes another path into the
  update. `range` means the target is too far. `X` and `zero` denote
  alternative trials. `live` rejects the alternative.
* [Comparisons](compares.csv) includes the descending-loop subset and
  wider unsigned comparisons against one. It reports the union of live
  successor registers and flags.
* [Offsets](indices.csv) includes rejections. An empty PC marks an
  operation without an independent physical span inside an outlined
  sequence. The liveness column refers to the move or address producer,
  or to the final store for a paired copy.

[Images](images.csv) lists the control length, four inventory counts,
then **total bytes saved against the control** for each experiment.
[Artifacts](artifacts.csv) contains actual linked lengths and hashes
at the original and shifted origins. When two plans select identical
edits the earliest mode below owns the artifact and measurements.
For example, TN's `general` is identical to `local`.

| Mode | Included choices |
|---|---|
| `base` | Existing release image |
| `carry` | Short back branches only |
| `loops` | Carry branches with the descending zero tests taking priority |
| `step` | Short Y adjustments only |
| `offsets` | Y adjustments and the one-read copy |
| `local` | Carry branches and Y adjustments |
| `compare` | All eligible comparisons with one, including descending guards |
| `general` | Compare first, remaining carry branches and Y adjustments |
| `both` | General rules and the two-read copy |
| `combined` | General rules and the one-read copy |
| `register` | Combined with a register replacing eligible ascending carry branches |
| `run` | Combined with one retained Y across consecutive stores where eligible |

[Trial](trial.py) edits whole listings and independently reconstructs
each expected XEX from control bytes, replacement opcodes and retained
operand relocations. It checks signed displacements, absolute and split
addresses, segment bounds, RUNAD and deferred storage. It compares
LF and CRLF through the actual listing edit and assembly paths at the
original origin and `$0200` higher. It reuses the [MADS and TN harness](../6502-branch-destinations/link.py).
[Timings](timings.csv) are actionc-vm cycles for opening 64 files,
panel swap and two copy cases, with the arena in hex and peak panel
stack in bytes. The harness also exercises directory, menu and command
dispatch behavior with stubbed I/O.

[Check](check.py) runs each changed window in the native MADS artifact
against its control in py65. [CPU results](cpu.csv) group paired
executions by cycle difference (trial minus control). Loop edge 0 is
the back edge and 1 is the other destination. For a standalone comparison
(`test`), 0 is taken and 1 is fallthrough. Straight-line edits have
only edge 0. `run` exercises the complete five-store sequence together.
`X` denotes the register variant. The check compares the successor,
stack pointer, relevant registers and flags and affected application
memory. The indexing tests exercise the adjusted Y or the actual copy
and stores. The copy uses bases `$7100`, `$71FD` and `$70FF`. An
intervening change simulates a counter becoming `$FF` before `INC` or
a second index read returning a different byte. Arithmetic is binary.
The emulator does not certify bus timing or asynchronous behavior.

## MUSIC listing

The unedited native [MUSIC display list](../../../samples/toolkit/modern/MUSIC.DEM#L39)
assembles correctly. Changing the listing origin alone makes three
numeric branch operands go out of range. These bytes are ANTIC data
decoded as instructions. The high byte of the final display-list
self-pointer is also printed as a literal. For the second origin only,
the audit emits the three data pairs literally and restores the high
byte from the matching low/high relocation. The compiler is unchanged.

Verify both shifted controls with fresh compiler builds in the archive
after the steps above.

```sh
for rt in cart standalone
do
    "$W/cargo/release/actionc" --mode mir6502 --runtime "$rt" \
        --origin 0x3200 -Os --listing "$W/music-$rt-3200.asm" \
        -o "$W/music-$rt-3200.xex" samples/toolkit/modern/MUSIC.DEM
done
PYTHONPATH="$D" python3 - "$W" <<'PY'
from trial import Image, project, work
for runtime in ("cart", "standalone"):
    im = Image("music-" + runtime)
    actual = (work / f"music-{runtime}-3200.xex").read_bytes()
    assert actual == project(im, (), im.origin + 512)
PY
```
