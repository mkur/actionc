# MIR6502 qualification of multiple address helpers

25 December 2026 · [Design](../../MIR6502_ADDRESS_OUTLINING_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_ADDRESS_OUTLINING_IMPLEMENTATION_PLAN.md)
· [Original audit](../6502-outline-pair/README.md)
· [32 images](qualification.csv) · [VM measurements](timings.csv)

**Keep both changes under optimized `-Os`.** Sharing additional indexed
addresses saved 7 bytes in TN and 80 in TNDBG. Sharing plain global
pointer copies saved a further 61 and 75 bytes. Every saved byte became
available to the file copy buffer. All four XEX files matched the audit's
experimental images byte for byte. The other 28 retained their previous
XEX files, listings and maps.

## Linked sizes at `$2C00`

| Program | Previous XEX | Indexed groups | Both patterns | Buffer start | Gain |
|---|---:|---:|---:|---|---:|
| TN cartridge | 9,286 | 9,279 | 9,218 | `$5B1A` → `$5AD6` | 68 |
| TN standalone | 9,300 | 9,293 | 9,232 | `$5B28` → `$5AE4` | 68 |
| TNDBG cartridge | 12,219 | 12,139 | 12,064 | `$668F` → `$65F4` | 155 |
| TNDBG standalone | 12,233 | 12,153 | 12,078 | `$669D` → `$6602` | 155 |

The first two slices retained the previous output and complete work
counters across all 32 cases. The indexed-only revision matched all four
`scale` hashes from the [linked trials](../6502-outline-pair/timings.csv).
The final compiler matched all 32 `all_sha256` hashes in the
[audit matrix](../6502-outline-pair/images.csv). PMG's two cartridge
programs kept their existing two-site indexed group.

The compiler compares its single proposal with the image **entering**
outlining. The previous compiler had already saved 194 linked bytes in
TN and 230 in TNDBG. This explains the different deltas in the trace and
the table above.

| Cartridge trace | Eligible / selected | Later call | Indexed sites by group | Copy sites by group | Estimate | Linked saving |
|---|---:|---:|---|---|---:|---:|
| TN | 33 / 33 | 6 | 19, 2 | 10, 2 | 263 | 262 |
| TNDBG | 46 / 46 | 8 | 22, 8, 2 | 11, 3 | 383 | 385 |

Each program rejected two unsupported forms, four sites in ineligible
routines and four sites without a qualifying call. There were no physical
mismatches or invalid linked calls. The [audit](../6502-outline-pair/README.md#what-the-compiler-can-prove)
explains the one-byte difference for the row pointer in TN. A call
invalidates the emitter's knowledge of Y. Branch relaxation and layout
also affect the linked result. An invalid binding rejects the entire
trial, even when another body would have been worthwhile on its own.

The complete work counters agreed with the control for all 32 size builds.
Each TN and TNDBG build retained three materializations, 24 emissions,
144 inner emission probes, one outlining finalization and one loop layout
trial. Both cartridge traces accepted the rotation. These counts measure
compiler work. Concurrent builds make wall-clock comparisons unreliable.

## Runtime tradeoff

| Program | Previous InitPanels | New InitPanels | SwapWin | Copy 256 | Copy 512 | Peak stack |
|---|---:|---:|---:|---:|---:|---:|
| TN cartridge | 692,364 | 721,760 | 1,044 | 39,977 | 262,895 | 10 |
| TN standalone | 692,407 | 721,800 | 898 | 39,179 | 260,364 | 10 |
| TNDBG cartridge | 692,348 | 721,830 | 1,050 | 43,137 | 276,258 | 10 |
| TNDBG standalone | 692,348 | 721,902 | 904 | 42,339 | 273,766 | 10 |

Times are CPU cycles. Stack use is in bytes during InitPanels. Previous
values come from the audit control. The [production runs](timings.csv)
reproduced the audit's cycle counts for both panels, both copy arenas and
the swap. Opening two 64-file directories cost 4.25% more in TN cartridge.
Each additional helper call costs 12 cycles. The directory workload
stubs some UI and disk operations, so it cannot estimate full UI latency
or disk throughput. In particular it skips the extra indexed helpers.
The [mixed VM regression](../../../tools/vm-runtime-tests/tests/address_outlining.rs)
executes both helper kinds before the same original call, checks the last
available stack pair and compares execution with outlining disabled.

## Controls and backend checks

The default goal, `-O2`, `-O3` and `-Os` with outlining disabled each
produced identical XEX files, listings, maps and complete work counters
for all 32 cases before and after the change.

With the internal `enable_peepholes` setting disabled, both revisions
compiled the same six ALLOCATE and CIRCLE cases with identical artifacts.
Both rejected the other 26 before emission. The verifier reported virtual
temporaries and abstract branch conditions, sometimes also comparison
destinations. This setting disables other MIR6502 transformations along
with outlining. [The control runner](plain.py) retained both compiler
drivers' diagnostics for failed builds. These were byte-identical.
All 32 work records matched and none attempted outlining.

The [MIR6502 release commands](../6502-outline-stack/QUALIFICATION.md#backend-checks)
passed 1,970 MIR6502 library tests, 833 code generation tests, 226
standard integration tests and 664 standard VM tests. All 19 opt-in
MADS checks and the opt-in TN workload passed separately. The additional
`cargo test --release --locked --lib compiler::artifacts::` run passed
nine listing tests. The [trace tests](../../../tests/mir6502_phase_trace.rs)
check the original operation ranges and three empty ranges after a copy
call. [Negative tests](../../../src/mir6502/outline/tests.rs) exchange
two valid destinations and their relocations and exercise exact rollback
at both selectors.

## Reproduction

Use a clean checkout with Rust, Python 3.10 or later and MADS. The
[driver](../6502-optimization-goals/measure.py) uses the recorded source
paths and origins for both Atari runtimes. Keep each release compiler
paired with its own `actionc-emit`. These commands run from the project
root and write into a fresh build directory.

```sh
set -eu
mkdir -p build
work=$(mktemp -d "$PWD/build/address-multi.XXXXXXXX")
report="$PWD/docs/benchmarks/6502-address-outlining"
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
measure_revision() (
    name=$1
    mkdir "$work/$name"
    git archive "$2" | tar -xf - -C "$work/$name"
    cd "$work/$name"
    export CARGO_TARGET_DIR="$work/$name-target"
    cargo build --release --locked --bin actionc --bin actionc-emit
    compiler="$CARGO_TARGET_DIR/release/actionc"
    driver=docs/benchmarks/6502-optimization-goals/measure.py
    python3 "$driver" "$compiler" "$work/$name-size" -Os
    case "$name" in
        base|final)
            python3 "$driver" "$compiler" "$work/$name-omitted"
            python3 "$driver" "$compiler" "$work/$name-balanced" -O2
            python3 "$driver" "$compiler" "$work/$name-speed" -O3
            ;;
    esac
)
measure_revision base a363458e
measure_revision one dd1d6a97
measure_revision two 07af6f32
measure_revision three 76cc790b
measure_revision final c9f84d23
sh "$report/controls.sh" "$work"
(
    cd "$work/final"
    export CARGO_TARGET_DIR="$work/vm"
    ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
        --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
        optimization_goal_directory -- --ignored --nocapture > "$work/tn-peak.log" 2>&1
)
python3 "$report/qualify.py" "$work"
cmp "$report/qualification.csv" "$work/qualification.csv"
cmp "$report/timings.csv" "$work/timings.csv"
```

[Controls](controls.sh) use separate disposable source copies to disable
outlining or peepholes in the existing configuration. The production builds
use the unmodified compiler. [Verification](qualify.py) compares artifacts
and complete work counters, checks the VM log and reassembles TN and TNDBG
for both runtimes. Each LF and CRLF listing at `$2C00` and `$2E00` must
match a fresh compile at the corresponding origin.

For the discovery counts, capture the complete events in the same shell.

```sh
(
    cd "$work/final"
    for program in TN TNDBG
    do
        "$work/final-target/release/actionc-emit" --profile modern --backend mir6502 \
            --runtime cart -Os --origin 0x2C00 --emit-map \
            --trace-mir6502 "$work/trace-$program" --trace-routine SetWin \
            --trace-max-bytes 64000000 "samples/tn/modern/$program.ACT" > "$work/$program.map"
    done
)
```
