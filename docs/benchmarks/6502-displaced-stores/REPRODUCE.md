# Reproducing the displaced store audit

Run from the root of a repository with the [report](README.md)
and commit `3a6eacbd`. The measurements used macOS arm64, Rust 1.99.0,
Python 3.15.3 with assertions enabled, py65 1.2.0 and MADS 2.1.8 on
`PATH`. The compiler probe runs in a disposable archive. All modified
source programs and trial binaries live in that scratch directory.

```sh
set -eu
D="$PWD/docs/benchmarks/6502-displaced-stores"
W=$(mktemp -d)
W=$(cd "$W" && pwd -P)
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
mkdir "$W/tree"
git archive 3a6eacbd | tar -xf - -C "$W/tree"
cd "$W/tree"
python3 -m venv "$W/py"
"$W/py/bin/python" -m pip install py65==1.2.0
python3 "$D/capture.py" "$W"
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
python3 docs/benchmarks/6502-branch-destinations/workload.py "$W"
python3 "$D/scan.py" "$W"
python3 "$D/variants.py" "$W"
"$W/py/bin/python" "$D/measure.py" "$W"
"$W/py/bin/python" "$D/path.py" "$W"
for name in images stores addresses trials cpu path tn
do
    diff -u "$D/$name.csv" "$W/$name.csv"
done
```

## What the files count

* [capture.py](capture.py) extends the [release probe](../6502-loop-ends-and-offsets/capture.py).
  It records the optimized NIR and selected physical MIR, emitted spans,
  relocations and liveness. Each image must match its prior SHA-256.
  The injection and [source substitutions](variants.py) check normalized
  LF and CRLF inputs. Compiler sources are restored after building.
* [scan.py](scan.py) reads debug records specific to the pinned compiler.
  [images.csv](images.csv) has one row per build. `indexed` includes
  ordinary, volatile and field-wrapped indexed places. `volatile` and
  `field` are subsets. `deref` and `offset_pointer` count dereference
  stores and the subset based on a pointer offset. `copies` requires
  a direct indexed load after stripping casts. `shifted_copy` also needs
  a displaced destination. `scale1` and `byte` progressively restrict
  `displaced` to stride one and then eight-bit indices. `bsort` counts
  the exact six-byte linked sequence independently.
* [stores.csv](stores.csv) contains the union of displaced destinations,
  reverse subtractions and indexed copies. `bits` is the final index
  width and `scale` the element size. `Add-k` means addition with a
  constant on the right, `Sub-k` means subtraction of a constant and
  `k-Sub` the reverse. Operand descriptions abbreviate names and omit
  casts. Routine, block and operation locate the record. The scan stops
  at block parameters, calls and other producers. It cannot find all
  algebraically equivalent expressions.
* [addresses.csv](addresses.csv) uses MIR block and operation numbers,
  independent of the NIR counts. It records every scale-one
  `AdvanceAddress` or `MaterializeIndexedAddress` using A for a byte
  index and an ordinary indirect scratch pair. Follow that pair to
  the first consumer in the same block. `pc` is the start of address
  preparation, `span` includes the consumer, `live` reports registers
  and flags after it. `pointer` and `static` count the store consumers
  in each group. The 82 preparations with word indices are counted
  separately in `word_index`. Scaled and paged forms are outside this
  MIR filter. A store can appear in both inventories.

## Trial checks

[measure.py](measure.py) checks the selected byte sequences before
editing listings. The [existing relocation checker](../6502-loop-ends-and-offsets/trial.py)
reassembles LF and CRLF listings at the native origin and two pages
higher. Each complete XEX has to match an independent projection
including fixups and the run vector. [trials.csv](trials.csv) lists 32
substitutions, their control sizes, local byte wins and both hashes.
`both` retains two index reads. `pair` shares one. `mask` covers REAL.
`src` changes just the source calculation in Plasma. `defer` also
delays the destination read. A prefix selects a corrected TN control.

The entry check measures exposure of incoming C and V. In a private
MIR clone the probe replaces scale-one advances and the immediately
preceding constant byte subtraction, when present, with flag-neutral
operations for C and V at the same positions. It queries the compiler's
[entry analysis](../../../src/mir6502/analysis/entry_flags.rs#L14)
before and after. QR_1D already allows both as inputs. The other
routines report `unknown` in both versions, so they publish no narrower
guarantee. This sensitivity check does not prove a complete MIR rewrite.
The final store in every trial has empty register and flag live-out in
the selected program. The production compiler would still need to
verify the actual transformed routines and the scratch pair lifetimes.

[cpu.csv](cpu.csv) summarizes 36,864 paired py65 executions at the
native origin. Every window runs with all 256 index values at three
destination alignments. Two-read variants additionally flip bit 7
between the reads. Plasma varies its second index by an odd-stride
permutation. Each run checks the destination, other application memory,
A, stack pointer, preserved status bits and X when unused. The model
ignores scratch `$AA..$AD`, dead registers and dead arithmetic flags.
The checks assume binary arithmetic and ordinary memory. They do not
model interrupts, bus side effects or all pairs of independent indices.

[path.py](path.py) uses the linked `Convert` routine on a synthetic
screen row, installs the active path table and level, then executes
the real `Handle` fragment from `Instr` setup up to the `Xio` call.
It checks the payload, guards, original filename, stack and CIO arguments.
The 14 builds or trial modes for each of four TN images exercise both
panels, four depths, base lengths 0–8 and empty or three-byte extensions
for **8,064 executions**. [path.csv](path.csv) retains the full-width,
empty-extension cases. Addresses and byte values use hexadecimal.
The original and its two hand substitutions must reproduce the dot.
The corrected variants must preserve the sentinel.

[tn.csv](tn.csv) compares 56 artifacts with the maintained
[TN workload](../6502-branch-destinations/workload.py) for menus,
dispatch, directory initialization, swapping and copying. The path
cycles are separate from these VM measurements. The workloads use
emulated I/O. There is no full MyDOS session or hardware timing claim.
