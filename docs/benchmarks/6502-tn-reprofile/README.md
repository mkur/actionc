# MIR6502 TN profile after placement consolidation and delayed callee analysis

> **Historical evidence.** See the [follow-up results](../6502-compile-time/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

20 December 2026 · Working tree based on `c6c70b38` · [Measurements](measurements.json)

The optimized release compiler took **13.74 seconds** to compile
[TN](../../../samples/tn/modern/TN.ACT) for the Action! cartridge at `$2C00`
(median of four serial runs). The 9,427-byte XEX matched the
[qualified image](../6502-placement-and-callee-analysis/README.md) byte for
byte. The single placement proposal took **83 ms** to construct and **6.40 s**
to evaluate. There were no callee retries.

**Investigate repeated verification during late optimization first.**
Emission requested 81 pre-emission verifications on just 18 distinct inputs.
Forty requests had the same verifier input as the preceding emission. The
eight callee analyses inside the core scope all had distinct inputs.

## What changed

Both policies used the same instrumented compiler. A uses staged
placement and early publication. D is the current optimized preset. The
reference run reproduced the [original audit](../6502-zp-allocation-audit/README.md)
image and work counters. The current trace reproduced the qualification
counters, including the 9,904 → 9,427 byte placement decision.

| TN cartridge | A | D |
|---|---:|---:|
| Core materializations | 5 | 4 |
| Callee tail retries | 5 | 0 |
| Whole-program callee analyses | 205 | 156 |
| Of which, rewrite policy | 149 | 101 |
| Of which, source-home policy | 56 | 55 |
| MIR verifications | 162 | 112 |
| Post-home analysis snapshots | 43,368 | 23,927 |
| Emission requests | 119 | 81 |
| Internal layout probes | 1,190 | 486 |
| Late preservation replays | 16 | 11 |

Nearly the entire reduction in callee analyses came from the rewrite
policy. The source-home policy still accounts for 2.52 seconds across 55
calls. The eight `core_callee_summary_builds` in the trace count only the
[core scope](../../../src/mir6502/materialize/callee_scope.rs).

## Where the time goes

The timers added about 1.5% to the median. All times below are medians from
the four instrumented runs. Each row in this first table excludes work
assigned to other rows. Independently rounded medians can differ from the
median total.

| Work | Seconds | Share of 13.94 s |
|---|---:|---:|
| [Whole-program callee analysis](../../../src/mir6502/analysis/known_callees.rs#L369) | 4.87 | 35.0% |
| [Post-home snapshots](../../../src/mir6502/analysis/posthome.rs#L49) | 3.26 | 23.4% |
| MIR verification excluding callee analysis | 0.83 | 5.9% |
| Emission and layout excluding verification | 0.50 | 3.6% |
| Remaining work, including lowering and rewrites | 4.48 | 32.1% |

The [callee solver](../../../src/mir6502/analysis/known_callees.rs#L441)
used 4.66 seconds across 890 fixed-point rounds and 60,520 routine summary
evaluations. Core materialization accounted for 3.03 seconds of snapshot
construction. Within the 3.26 seconds for snapshots, building
[home definitions](../../../src/mir6502/analysis/home_definitions.rs#L162)
took 1.52 seconds and computing machine values took 0.64 seconds.

### Cost by compiler decision

This table groups the same work by the decision that requested it.
Each row includes all nested analysis, verification and emission.

| Decision or stage | Seconds |
|---|---:|
| Captured comparison selection | 5.43 |
| Finish and emit the initial executable | 1.77 |
| Discover placement and check coverage | 0.083 |
| Evaluate the cross-call proposal | 6.40 |
| Check relocation and coordinate placement | 0.026 |
| Frontend and other preparation | 0.22 |

[Captured comparison selection](../../../src/mir6502/materialize/captured_comparisons.rs#L80)
used three core runs. The baseline, the four-routine proposal and the
three-routine recheck each took about 1.80 seconds. The selector checks the
combined layout again after dropping a routine. Only two runs are additional
to the need for a materialized program. Their cost is an upper bound on the
work a simpler selector could avoid.

The [placement continuation](../../../src/mir6502/preparation.rs#L111)
spent 2.07 seconds on core and helper work, 3.33 seconds on the later
optimization families, 0.92 seconds on emission preparation and 0.07 seconds
finalizing the image. This candidate saved 477 bytes.

### Repeated inputs

An independent run compared complete [typed MIR programs](../../../src/mir6502/ir.rs#L37)
using Rust equality. Callee keys also include mutable flag policy,
successful-return policy and source-home origin. Verifier keys include
phase, binding readiness and origin. Each distinct count is local to its row.

| Consumer | Calls | Distinct inputs | Inclusive seconds |
|---|---:|---:|---:|
| All callee analysis | 156 | 37 | 4.87 |
| ↳ Core scope | 8 | 8 | 0.19 |
| ↳ Verifier | 52 | 9 | 2.38 |
| ↳ Late optimization families directly | 60 | 14 | 1.40 |
| ↳ Late cleanup directly | 34 | 17 | 0.80 |
| ↳ Other | 2 | 2 | 0.09 |
| All MIR verification | 112 | 32 | 3.21 |
| ↳ Inside emission requests | 81 | 18 | 2.48 |

Each [emission request](../../../src/mir6502/emit.rs#L140) verifies its
input. The [verifier](../../../src/mir6502/verify.rs#L294) can build
[residence facts](../../../src/mir6502/parameter_homes/calls.rs#L30) for
bound storage. Of the 2.98 seconds inside emission, 2.48 seconds were in
verification and 1.83 seconds of that were in callee analysis. The 486
internal layout probes together took 0.30 seconds. Adding those nested
costs to the emission total would count the same time twice.

Across all 96 pre-emission checks, 55 inputs matched the preceding check
in that phase. The [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_ANALYSIS_REUSE_IMPLEMENTATION_PLAN.md)
limits reuse to unchanged programs with the same phase, binding state and
origin. The [follow-up measurements](../6502-analysis-reuse/README.md)
found 57 reusable checks within these lifetimes, including nonconsecutive
requests. All 81 emissions still computed their own layouts and outputs.

### Independent CPU sampling

Two macOS `sample` runs on the uninstrumented compiler at 2 ms intervals
found the host heap allocator (`libsystem_malloc.dylib`) at the top of
3,345 of 6,415 stacks and 3,183 of 5,980 stacks (52.1% and 53.2%). The
first overlapped a Rust build. The second ran separately. In that second
sample, 1,053 allocator samples occurred under callee analysis and 721 under
snapshot construction. These costs overlap the stage times above. The
samples measure host CPU activity. They do not measure bytes allocated or target ZP pressure.

## Reproduction

The compiler and input SHA-256 values match the previous qualification,
including local source changes. The commit alone does not capture those
changes. The [probe generator](instrument.py) copies the compiler into a
scratch directory, links its build inputs and inserts [nested timers](timer.rs)
in that copy. The linked [driver](../../../tools/compare6502/placement_trials.rs)
selects modern entry-reachable TN with optimized NIR. Run from the repository
root on a host supporting symbolic links.

```sh
set -eu
out=$(mktemp -d)
python3 docs/benchmarks/6502-tn-reprofile/instrument.py "$out"
build_probe() {
  export CARGO_TARGET_DIR="$out/$1-target"
  cargo build --locked --release --lib --manifest-path "$2"
  lib="$CARGO_TARGET_DIR/release"
  rustc --edition 2024 -O "$3" -L dependency="$lib/deps" \
    --extern actionc="$lib/libactionc.rlib" \
    --extern serde_json="$(find "$lib/deps" -name 'libserde_json-*.rlib' | head -1)" \
    -o "$out/$1"
}
build_probe baseline Cargo.toml tools/compare6502/placement_trials.rs
build_probe profile "$out/instrumented/Cargo.toml" "$out/driver.rs"
"$out/baseline" "$out" D TN cart
TN_COMPARE_INPUTS=1 "$out/profile" "$out" D TN cart time > "$out/equal.json"
run_pair() {
  "$out/$2" "$out" D TN cart time > "$out/$1-$2.json"
  "$out/$3" "$out" D TN cart time > "$out/$1-$3.json"
}
run_pair 1 baseline profile
run_pair 2 profile baseline
run_pair 3 profile baseline
run_pair 4 baseline profile
"$out/baseline" "$out" A TN cart
"$out/profile" "$out" A TN cart time > "$out/reference.json"
```

The first ordinary D run verifies traced and untraced output equality,
including maps and relocations. All timed runs disable tracing and compare
the packaged bytes with the saved image outside the timer. The interval
covers source loading through XEX packaging. The input equality run also
serves as a warm-up and is excluded from all timing samples.

Each recorded path contains the call count, inclusive nanoseconds and
nanoseconds excluding timed children. To reconstruct the non-overlapping
table, assign each path's exclusive time to the first matching category
in table order among its enclosing functions, including the function itself.
Count distinct pairs of policy key and program ID in `equal.json` for
verification and callee analysis. The emission observation records only a
reference count, so it cannot establish complete emission identity.
