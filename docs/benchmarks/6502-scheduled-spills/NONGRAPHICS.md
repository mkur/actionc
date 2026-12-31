# Why the non-graphics suite grew by 49 bytes under `-Os`

31 December 2026 · `ab3e08a6` · Standalone MIR6502 · Origin `$2000`
· [Image hashes and compiler work](nongraphics.csv)

**The scheduled allocator now recovers all 49 bytes.** Scoping the
floating-point workspace to its callers saved 43 bytes. Reusing `$A2`
across two wide calls saved six more. The 4,470-byte XEX matches the
default compiler's output byte for byte.

## Where the 43 bytes go

The [non-graphics suite](../../../samples/benchmarks/suite-nongraphics.act)
declares 13 of the 16 scratch bytes in `$E0–$EF`.
[Monte Carlo](../../../samples/benchmarks/bench/montecarlo.act#L5-L7)
alone covers `$E0–$EA` and `$EC–$ED`. The default compiler reuses the
three remaining addresses in these routines.

| Routine | Spill at `$EB` | Spill at `$EE` | Spill at `$EF` | Extra code | Extra data |
|---|---:|---:|---:|---:|---:|
| `SUPPORT.StopTimer` | 8 | 9 | — | 9 | 2 |
| `SIEVE1899.Run` | 22 | 23 | — | 8 | 2 |
| `MONTECARLO.Run` | 72 | 73 | 27 | 19 | 3 |
| **Total bytes** | | | | **36** | **7** |

Each of the 36 instructions gains one operand byte in absolute mode.
The listings show 18 `LDA`, 15 `STA`, two `STX` and one `ADC`.
Each spill also needs one byte of storage. All seven qualify for
[block-local remapping](../../../src/mir6502/materialize/spills.rs#L1662-L1738).
The original scheduled compiler reached that pass with **zero free bytes** in
each routine. The later cross-call spill pass has no role in this loss.

## Why those three addresses disappeared

The [default scratch inventory](../../../src/mir6502/materialize/zp.rs#L643-L647)
starts from declarations and persistent storage. The [scheduled pool](../../../src/mir6502/parameter_homes/zero_page.rs#L18-L49)
also includes [numeric observations](../../../src/mir6502/parameter_homes/physical.rs#L512-L552).
The original scan combined explicit accesses with the read and write
regions of calls. Converting those regions to a single set of bytes
lost the distinction between a caller's workspace and a fixed address.

I traced every observation covering `$EB`, `$EE` or `$EF` in the initial
inventory. All came from 14 canonical Atari floating-point package (FPP)
calls, five in `LUDOLPHIAN.Run`, five in `FLOATING_REAL.Run` and four in
`ATARI.REAL.Sqrt`. Each reads and writes [all 44 bytes from `$D4` through
`$FF`](../../../src/mir6502/ir.rs#L1549-L1574). The three spill owners
make none of those calls. The compiler already [reserves the workspace
in each calling routine](../../../src/mir6502/materialize/zp.rs#L307-L344).

Two source controls confirm the distinction. Removing both REAL benchmark
calls restored all seven placements in the unmodified scheduled compiler.
Keeping either REAL benchmark lost all seven. With both removed, adding
an explicit byte at `$EB` kept that byte unavailable and allowed six
placements at `$EE` and `$EF`. The full and compatibility suites genuinely
occupy the entire window through [Landscape's fixed array and two bytes](../../../samples/benchmarks/bench/landscape.act#L9-L12).
Both compilers keep all seven spills in memory there.

## The independent six bytes

The original allocator reserved the register prefix at `$A0–$A2`
whenever more than three argument bytes were passed. The two affected
calls write the trailing bytes first and load A, X and Y directly.

| Caller and object | Call | Actual setup stores | Extra bytes |
|---|---|---|---:|
| `YOSHPLUS.Run.resultIndex` | [SaveIterations](../../../samples/benchmarks/bench/yoshplus.act#L24) | `$A3–$A5` | 2 code + 1 data |
| `FLOATING_REAL.Run.__mir_real_scratch_9` | [Sqrt](../../../samples/benchmarks/bench/floating_real.act#L15) | `$A3` | 2 code + 1 data |

The default compiler assigns both objects to `$A2` in separate routines.
Omitting only `$A2` from the early wide-call setup reservation recovered
both. Other argument expressions can require staging in `$A2`, so this
probe alone would be unsafe as a general rule.

## What the probes established

The scratch probe excluded only the structured regions of calls matching
[`MirAtariFppService::from_canonical_call`](../../../src/mir6502/ir.rs#L1521-L1524)
from the scratch inventory. It retained declarations, ordinary numeric
operands, the named-home inventory and the calls' actual effects.

| Change to the scheduled compiler | XEX bytes | Materializations | Outcome |
|---|---:|---:|---|
| None | 4,519 | 1 | Scheduled |
| Scratch selection alone | 4,470 | 4 | Capacity check failed, default retry |
| Also use that inventory for frozen capacity | 4,470 | 4 | Final scratch check failed, default retry |
| Also use it for final scratch checks | 4,476 | 1 | Seven placements recovered |
| Only omit `$A2` from wide setup | 4,513 | 1 | Two named homes recovered |
| Both changes through verification | 4,470 | 1 | Byte-identical to default, no retry |

Both failed probes first rejected `StopTimer` at `$EB`. The final probe
visited 49 routines, solved three layouts and encoded three images.
The default compiler solved 20 layouts. These are compiler work counts.
The audit measured size and image identity only.

To reproduce the two controls, run from the repository root at
`ab3e08a6` with `ACTIONC_MIR6502_SELECTION` unset for the first build.

```sh
cargo build --locked --release --bin actionc --target-dir build/default
ACTIONC_MIR6502_SELECTION=callee-first cargo build --locked --release \
  --bin actionc --target-dir build/scheduled
for build in default scheduled; do
  dir="build/$build"
  "$dir/release/actionc" --mode mir6502 --runtime standalone -Os \
    --origin 0x2000 --listing "$dir/suite.asm" -o "$dir/suite.xex" \
    samples/benchmarks/suite-nongraphics.act
done
```

## Implemented workspace change

The [shared scan](../../../src/mir6502/parameter_homes/zero_page.rs#L18-L49)
records canonical FPP callers separately from permanent exclusions.
Local scratch [selection](../../../src/mir6502/materialize.rs#L1709-L1719),
[frozen capacity](../../../src/mir6502/parameter_homes/initial/ordered.rs#L28-L47)
and [final checking](../../../src/mir6502/parameter_homes/physical.rs#L172-L211)
preserve the workspace in those callers. Named homes and cross-call spills
keep their existing global reservation. These measurements precede the
wide-call change.

| Standalone non-graphics suite | Before | After | Saved |
|---|---:|---:|---:|
| `-Os` | 4,519 | 4,476 | 43 |
| `-O2` | 4,709 | 4,662 | 47 |

Both builds visited 49 routines with one program scan, one materialization
and zero fallbacks. The `-Os` image matches the `scratch-through-verification`
[probe hash](nongraphics.csv) and recovers all seven placements. The
other 31 standalone `-Os` images were byte-identical to their pre-fix
controls. The [VM regression](../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)
checks integer values around an actual FPP multiplication under both presets.

## Implemented wide-call change

The [scheduled allocator](../../../src/mir6502/parameter_homes/cross_call.rs#L293-L303)
keeps the fixed tail from `$A3` onward. For direct Action calls with
canonical homes, it [checks the arguments against adjacent producers](../../../src/mir6502/materialize/calls.rs#L3378-L3406)
in a single backward scan. Both calls above qualify, including the
repeated address passed to `Sqrt`. Complex expressions and unknown
setups retain the full reservation.

| Standalone non-graphics suite | After workspace fix | After wide-call fix | Saved |
|---|---:|---:|---:|
| `-Os` | 4,476 | 4,470 | 6 |
| `-O2` | 4,662 | 4,656 | 6 |

The `-Os` build visited 49 routines, materialized once and verified the
image without a fallback. Across 32 standalone `-Os` cases the full suite
also shrank by six bytes and the compatibility suite by three. Bobs moved
two zero-page locals without changing size. The other 28 images were
byte-identical to their post-workspace controls.
