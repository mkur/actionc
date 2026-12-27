# MIR6502 pointer retention through zero-page arithmetic

26 December 2026 · [Audit](../6502-address-across-calls/README.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_POINTER_RETENTION_ZP_READ_IMPLEMENTATION_PLAN.md)
· [Machine contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#L592)

**TN and TNDBG save 36 bytes each under `-Os` and 44 under `-O2` and
`-O3` on both runtimes.** The 64-file TN panel workload takes 5.58%
fewer cycles under `-Os`. The gain comes from two assignments in
[`FormatDirectoryRow`](../../../samples/tn/modern/TN.ACT#L420).
No Action! source, frame layout, calling convention or placement policy
changed.

## Linked images

The control is `0338ccab`. The [audit and plan](../6502-address-across-calls/README.md)
at `d944d2f0` leave the compiler unchanged. Production code is in
`cd0e6d65`, with additional regressions in `9c94a7a2`. The release builds
used the standard compiler and emitter without audit instrumentation.

| Program at `$2C00` | Goal | Cartridge XEX | Standalone XEX | Saved per image |
|---|---|---:|---:|---:|
| TN | `-Os` | 8,995 → 8,959 | 9,009 → 8,973 | 36 |
| TNDBG | `-Os` | 11,608 → 11,572 | 11,622 → 11,586 | 36 |
| TN | `-O2`, `-O3` | 9,397 → 9,353 | 9,411 → 9,367 | 44 |
| TNDBG | `-O2`, `-O3` | 12,366 → 12,322 | 12,380 → 12,336 | 44 |

All 126 control hashes and all 126 production hashes matched the
[`base` and `read` columns](../6502-address-across-calls/images.csv).
The matrix covers 32 release builds per goal plus 30 additional size
builds. **14 images shrank, 112 were byte-identical and none grew.**
Each affected source and runtime also produced identical default and
`-O2` images.

The two other savings were for the [different-index test](../../../tests/support/pointer_zp_read.rs)
with the index at `$E0` and a preserving call. It shrank from 121 to
99 bytes on both runtimes. The ordinary-index case already reused the
pointer and stayed at 105 bytes. When the callee writes through another
pointer, both versions retain the second setup and stay at 162 bytes
with an ordinary index or 155 with the zero-page index.

## What disappeared

The [setup query](../../../src/mir6502/analysis/record_bases/retention.rs#L898)
now keeps the origins of the two spill bytes across `SBC.Z global_i`.
The original index calculation and call execute in place. The complete
`-Os` materialized MIR diff for TN and TNDBG on each runtime consists
of two deletions of the following sequence.

```text
a =.b load spill sp52+0
store.b fixed_zp $AC, a
a =.b load spill sp53+0
store.b fixed_zp $AD, a
```

[Late cleanup](../../../src/mir6502/late_cleanup/mod.rs#L347) removes
the now unused captures. Spills 52 and 53 still have allocated bytes.
In size mode, four three-byte calls disappear from the row formatter,
which shrinks from 197 to 185 bytes. The capture and reload helpers
free another 13 and 11 bytes. The eight `ACTIONC.OUTLINE.Copy` calls
and four `Internal` calls remain. In the other goals the captures and
reloads were inline. Removing two of each reduces the routine from
284 to 240 bytes.

All 14 changed listings reassembled with MADS using LF and CRLF.
Each original listing matched at its original origin and after a
`+$0200` move. Each freshly generated listing at the new origin also
matched the independently compiled image. The checks verified RUNAD,
routine addresses and signatures in the maps, traced and untraced
images and maps, and the [compiler work counts](../6502-address-across-calls/work.csv).
Each size build of TN and TNDBG still used three materializations, 24
emissions, 144 inner probes and one outlining trial.

## Execution

The [panel workload](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L938)
reproduced all eight [timing rows](../6502-address-across-calls/timings.csv)
for TN and TNDBG under balanced and size goals. It checks both panels,
tags, sorting, menus, swaps and the two copy sizes. Peak panel stack
use stayed at ten bytes. Swap timings held steady.

| Size build | Copy buffer | 64-file panel cycles | Copy 256 cycles | Copy 512 cycles |
|---|---|---:|---:|---:|
| TN cart | `$59F7` → `$59D3` | 743,166 → 701,682 | 40,691 → 39,719 | 270,985 → 264,504 |
| TN standalone | `$5A05` → `$59E1` | 743,286 → 701,802 | 39,893 → 38,921 | 268,461 → 261,981 |
| TNDBG cart | `$642C` → `$6408` | 742,976 → 701,516 | 45,164 → 44,187 | 289,926 → 283,446 |
| TNDBG standalone | `$643A` → `$6416` | 743,063 → 701,608 | 44,366 → 43,394 | 287,418 → 280,938 |

The copy arena moves with the end of the image. Copy cycle changes
depend on that layout. The [fixture VM test](../../../tools/vm-runtime-tests/tests/pointer_retention.rs#L451)
checks 256 seeds for all four variants at `$3000` and `$41C7` on both
runtimes. All 4,096 calls preserved input bytes, returned with the
expected stack pointer and produced the expected destination, second
buffer and guard bytes. Both the integration and VM tests were also
rebuilt and run against an isolated CRLF copy of the embedded fixture.

## Reproduction

Run from the root of a clean checkout containing this report. Use
Python with assertions enabled and MADS on PATH. The measurements used
macOS arm64, Rust and Cargo 1.99.0, Python 3.15.3 and MADS 2.1.8.

```sh
set -eu
W=$(mktemp -d)
W=$(cd "$W" && pwd)
D=docs/benchmarks/6502-address-across-calls
Q=docs/benchmarks/6502-pointer-retention-zp-read
export PYTHONDONTWRITEBYTECODE=1
mkdir "$W/control" "$W/base" "$W/new"
git archive 0338ccab | tar -xf - -C "$W/control"
(
    cd "$W/control"
    CARGO_TARGET_DIR="$W/control-target" cargo build --release --locked --bin actionc --bin actionc-emit
)
cp "$W/control-target/release/actionc" "$W/control-target/release/actionc-emit" "$W/base/"
export CARGO_TARGET_DIR="$W/target"
cargo build --release --locked --bin actionc --bin actionc-emit
cp "$W/target/release/actionc" "$W/target/release/actionc-emit" "$W/new/"
python3 "$D/collect.py" "$W"
python3 "$D/focused.py" "$W"
python3 "$Q/compare.py" "$W"
python3 "$Q/verify.py" "$W"
ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
    --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
    optimization_goal_directory -- --ignored --nocapture > "$W/tn.log" 2>&1
python3 "$Q/tn.py" "$W"
```

[Image comparison](compare.py) reuses the audit inventory and neutral
sources. [Listing and map checks](verify.py) cover all changed images.
[TN checks](tn.py) verify the MIR diff, size accounting, buffers and VM
log. The [backend checks](../6502-outline-stack/QUALIFICATION.md#backend-checks)
cover the standard MIR6502, code generation, integration and VM suites
and opt-in MADS targets.

The release run passed 2,004 MIR6502, 833 code generation and nine
compiler artifact library tests, 229 integration tests and 675 VM tests.
All 19 opt-in MADS tests and the TN workload matrix passed separately.
Other ignored tests were outside this qualification.
