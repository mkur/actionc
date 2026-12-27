# MIR6502 TN profile after lazy pre-home analysis

> **Historical evidence.** See the [verification transfer results](../6502-verification-transfer/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

The release compiler took **3.589 s** for optimized cartridge TN at
`$2C00`. Whole-program callee analysis was the largest cost at **1.235 s**.
The most promising place to start is **pre-emission verification between
adjacent late selectors**. The compiler repeated 16 checks that took
330 ms, including 200 ms of source-home callee analysis. A
[scratch experiment](#verification-experiment) cut the median by **9.0%**.

## Profile

The reference machine was an Apple M1 Pro running macOS with Rust 1.99.0.
The working tree at `270b84a5` included local compiler edits. The Rust
source fingerprint, input hashes, 9,427-byte XEX, full code generation
output, trace events and decision report matched the
[qualified build](../6502-lazy-prehome/README.md).
Six warmed release runs ranged from 3.585 to 3.590 s. The paired
instrumented runs had a 3.725 s median, 3.8% higher.

| Work | Median |
|---|---:|
| Whole-program callee analysis | 1,235 ms |
| Emission and layout | 491 ms |
| Pre-home analyses on first use | 393 ms |
| MIR verification | 348 ms |
| Remaining post-home driver work | 238 ms |
| Post-home snapshots and first queries | 231 ms |
| Remaining pre-home driver work | 165 ms |
| Pre-home snapshot construction and CFG checks | 12 ms |
| Other MIR6502 work | 510 ms |
| Input loading, frontend, NIR and packaging | 104 ms |

Each interval contributes once per run. Rows are rounded independently.
Emission took 1.161 s including nested checks. The table counts those
checks and their callee solves separately. The 480 layout probes took
297 ms within the emission total.

Compared with the [earlier profile](../6502-tn-post-scheduling/README.md),
pre-home construction and analysis fell from 2.114 s to about 405 ms.
Of that, reaching definitions took 362 ms across 845 builds in 8,679
snapshots. Temporary and home liveness stayed unused on TN.

The compiler still ran three core materializations and accepted the one
placement that cut the image from 9,904 to 9,427 bytes. There were no
callee tail retries. The 80 callee solves evaluated 12,910 routine bodies
in 450 rounds. Machine value flow accounted for 601 ms and register
preservation for 143 ms within those solves.

## Which work repeats

A separate run compared complete typed `MirProgram` values. Callee
identity includes analysis policy and origin. Verification also requires
the same phase and binding readiness. Emission requires the same origin,
physical-memory mode and ordered reference programs. The
[summary script](summarize.py) checked request keys, paths, callee call
sites and selector boundaries against every timed run.

| Request | Calls | Distinct inputs | Time after first occurrence | Matches across adjacent selectors | Time in those matches |
|---|---:|---:|---:|---:|---:|
| Source-home summaries | 25 | 10 | 377 ms | 8 | 200 ms |
| Rewrite summaries | 55 | 25 | 329 ms | 14 | 154 ms |
| Pre-emission verification | 38 | 17 | 167 ms | 16 | 129 ms |
| Other verification | 13 | 11 | 9 ms | 0 | 0 ms |
| Emission without physical memory | 48 | 14 | 177 ms | 7 | 37 ms |
| Emission with physical memory | 32 | 29 | 19 ms | 3 | 19 ms |

Across the compile, 105 repeated requests accounted for **1.078 s** of
exclusive time. This includes independent candidates, replays and checks
after edits. Equal values alone cannot establish that the earlier result
is still valid. For instance, all 11 preservation replays repeated rewrite
analysis (121 ms), but each still has its own physical proof obligations.

### Adjacent selectors

The [late pipeline](../../../src/mir6502/mod.rs) invoked nine selectors
on the initial image and nine more after placement. For each of the 16
transitions, we compared the previous selector's **returned program** with
the next selector's input. We counted a request once if both selectors
made it for that program with the same key. This excludes requests on
rejected candidates and keeps the two images separate.

| Previous selector | Transitions | Rewrite summaries | Verification including source-home analysis | Emission |
|---|---:|---:|---:|---:|
| Left MIR unchanged | 5 | 33 ms | 88 ms | 19 ms |
| Returned changed MIR | 11 | 121 ms | 242 ms | 37 ms |

The 48 matching requests accounted for **539 ms**. Only three of the
14 repeated rewrite solves followed an unchanged selector. Concentrating
on those three solves would address about 33 ms. The more expensive
pattern was a fresh [pre-emission check](../../../src/mir6502/pre_emission.rs)
at every transition. In the placed image each of those eight checks
triggered another [source-home analysis](../../../src/mir6502/parameter_homes/calls.rs).
Counting verification inclusively and adding those solves again would
double-count 200 ms.

## Verification experiment

A [scratch control](control.py) tested only the 16 checks. During one
selector it recorded successful bound pre-emission checks. It kept at
most one result for the returned program and offered it only to the next
selector, once, at the same origin. It compared full typed MIR at both
boundaries. Each placement had a separate owner. The control left
physical maps, emission, rewrite summaries and preservation replays alone.

First we reran the verifier on every match, both with tracing and without
it. All 16 matched in each run. We then timed the control with the
duplicate checks omitted, including the cost of cloning and comparing
programs. The profile, recheck and control builds all reproduced the
release XEX, complete output, trace events and decision report byte for
byte. All drivers also checked traced and untraced output for equality.

| Pair | Order | Release | Control | Saved |
|---|---|---:|---:|---:|
| 1 | Release first | 3.567 s | 3.252 s | 315 ms |
| 2 | Control first | 3.588 s | 3.262 s | 326 ms |
| 3 | Release first | 3.708 s | 3.342 s | 366 ms |
| 4 | Control first | 3.604 s | 3.285 s | 320 ms |

The median fell from **3.596 to 3.273 s (9.0%)** in this separate paired
comparison. Peak process RSS across the four runs was 93.3 MiB for
release and 93.6 MiB for the control. This experiment covers TN only.

**Recommendation.** Investigate how the pipeline can keep a verified
input alive when a selector returns its baseline or accepts a verified
proposal unchanged. Start with the [existing ownership rules](../../archive/implementation-plans/mir6502/MIR6502_ANALYSIS_REUSE_IMPLEMENTATION_PLAN.md#reuse-boundaries).
Today the proof expires with the immutable borrow. The control uses
equality across borrows to measure potential savings. It does not prove
that this transfer is safe in general. A production design must establish
how the exact verified program reaches the next selector, including
what happens after a partial rollback. Keep the existing fresh check
whenever that identity or the origin changes. The compiler is unchanged.

## Reproduction

The [measurements](measurements.json) record the source and artifact hashes,
raw times, work counts and individual transitions. If your source fingerprint
differs, collect a fresh baseline. The [instrumentation](instrument.py)
reuses the [post-scheduling profiler](../6502-tn-post-scheduling/instrument.py)
and times lazy constructors inside their `get_or_init` closures.
Only the untimed equality census retains copies for request comparisons.

Run from the repository root with a new directory outside the checkout.
The [driver](../6502-analysis-reuse/driver.py) measures source loading through
XEX packaging. It checks the reference image outside the timed interval.

```sh
set -eu
bench=docs/benchmarks/6502-tn-post-lazy
out=$(mktemp -d)
python3 -B docs/benchmarks/6502-analysis-reuse/driver.py "$out/release.rs"
python3 -B "$bench/instrument.py" "$out"
python3 -B "$bench/control.py" "$out/control-tree"

build_driver() {
  export CARGO_TARGET_DIR="$out/$1-target"
  cargo build --locked --release --lib --manifest-path "$2"
  lib="$CARGO_TARGET_DIR/release"
  rustc --edition 2024 -O "$3" -L dependency="$lib/deps" \
    --extern actionc="$lib/libactionc.rlib" \
    --extern serde_json="$(find "$lib/deps" -name 'libserde_json-*.rlib' | head -1)" \
    -o "$out/$4"
}
build_driver release Cargo.toml "$out/release.rs" release
build_driver profile "$out/instrumented/Cargo.toml" "$out/driver.rs" profile
build_driver profile "$out/instrumented/Cargo.toml" "$out/release.rs" check
build_driver trial "$out/control-tree/Cargo.toml" "$out/release.rs" trial
unset TN_COMPARE_INPUTS TN_RECHECK
"$out/release" "$out/base" D TN cart
"$out/check" "$out/verified" D TN cart
TN_RECHECK=1 "$out/trial" "$out/rechecked" D TN cart 2> "$out/recheck.log"
"$out/trial" "$out/variant" D TN cart
TN_COMPARE_INPUTS=1 "$out/profile" "$out/base" D TN cart time > "$out/equal.json"
for arm in release profile; do
  "$out/$arm" "$out/base" D TN cart time > "$out/warm-$arm.json"
done
for i in 1 2 3 4 5 6; do
  if [ $((i % 2)) -eq 1 ]; then set -- release profile; else set -- profile release; fi
  for arm in "$@"; do
    "$out/$arm" "$out/base" D TN cart time > "$out/$i-$arm.json"
  done
done
python3 -B docs/benchmarks/6502-compile-time/pairs.py "$out/base" \
  "$out/release" "$out/trial" --cases TN > "$out/control.json"
python3 -B "$bench/summarize.py" "$out" > "$out/measurements.json"
```

The two generators produced matching Rust for LF and CRLF inputs after
normalizing host paths and line endings. The earlier eager profiler also
generated identical Rust before and after the shared helper change.
