# MIR6502 TN profile after callee scheduling

> **Historical evidence.** See the [follow-up results](../6502-lazy-prehome/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

**Compute pre-home analyses on first use.** A temporary release build
reduced the median time to compile optimized cartridge TN from **5.567 s
to 3.684 s** (33.8%). All four pairs improved. The 9,427-byte XEX,
complete code generation output, trace events and decision report matched
byte for byte. This experiment covered TN at `$2C00` only. The subsequent
[production measurements](../6502-lazy-prehome/README.md) cover all three
implementation slices and 13 release cases.

The [previous qualification](../6502-compile-time/README.md) measured
5.435 s. The [source and input hashes](measurements.json) match that
build. This profile uses a fresh baseline for each timing comparison.

## Controlled experiment

The [scratch control](control.py) placed each of the six eager fields in
its own `OnceCell` inside the existing immutable pre-home snapshot.
It kept CFG validation eager, retained the same analyses and created a
fresh snapshot on each generation. There is no reuse across edits.

| Pair | Order | Release | On demand | Saved |
|---|---|---:|---:|---:|
| 1 | Release first | 5.548 s | 3.681 s | 1.867 s |
| 2 | On demand first | 5.635 s | 3.660 s | 1.975 s |
| 3 | Release first | 5.548 s | 3.743 s | 1.804 s |
| 4 | On demand first | 5.585 s | 3.688 s | 1.897 s |

The [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_LAZY_PREHOME_ANALYSIS_IMPLEMENTATION_PLAN.md)
starts with reaching definitions, then defers liveness and the remaining
fields. It covers unchanged, blocked and rewritten routines and the release
comparisons needed to qualify this change beyond TN.

## What the compiler actually used

A [pre-home snapshot](../../../src/mir6502/analysis/prehome.rs) belongs to one
immutable routine generation. In the profiled compiler its constructor
validated the CFG, then computed six analyses before the matcher knew what
it needed. Machine liveness already ran on demand. A scratch probe
measured construction time and recorded whether each accessor was ever
called before the snapshot was dropped.

| Analysis | Snapshots built | Snapshots read | Build time | Time for unread results |
|---|---:|---:|---:|---:|
| Reaching definitions | 8,679 | 845 | 1,452 ms | 1,082 ms |
| Home liveness | 8,679 | 0 | 209 ms | 209 ms |
| Temporary liveness | 8,679 | 0 | 191 ms | 191 ms |
| Parameter availability | 8,679 | 20 | 95 ms | 95 ms |
| Use-def index | 8,679 | 873 | 86 ms | 70 ms |
| Dominance | 8,679 | 863 | 56 ms | 43 ms |

The six fields account for **1.696 s of unread work** per compile. This
is the median of per-run sums. Each row is rounded independently.
The [pre-home rewrite driver](../../../src/mir6502/rewrite/driver.rs) built
7,112 snapshots. The other 1,567 came from callers outside that driver.
Changing the snapshot itself covers both groups. A zero in this table
applies only to this TN build. Other inputs can still need that analysis.

## Time by kind of work

The current release median was **5.665 s**. The instrumented median was
**5.741 s**, 1.3% higher. Each timed span contributes its own time once
to the table below. Verification excludes nested callee solves. Emission
excludes both. The pre-home and post-home driver rows exclude the snapshot
work already assigned above them.

| Work | Median |
|---|---:|
| Pre-home snapshot construction | 2.114 s |
| Whole-program callee analysis | 1.252 s |
| Emission and layout | 0.506 s |
| MIR verification | 0.355 s |
| Post-home snapshots and lazy fields | 0.237 s |
| Remaining pre-home driver work | 0.339 s |
| Remaining post-home driver work | 0.242 s |
| Other MIR6502 work | 0.585 s |
| Input loading, frontend, NIR and packaging | 0.109 s |

Within callee analysis, machine value flow took 610 ms and register
preservation took 144 ms. The 80 solves evaluated 12,910 routine bodies
across 450 rounds. The totals agree with the
[previous qualification](../6502-compile-time/README.md#where-the-time-went).

## Time by compiler decision

This view includes the nested work in each decision. It describes the
same compile as the table above. The three core materializations took
3.182 s in total, including the pre-home work identified above.

| Decision | Median |
|---|---:|
| Comparison baseline | 1.056 s |
| Three-routine comparison proposal | 1.057 s |
| Other comparison selection and costing | 0.026 s |
| Finish late optimizations on the initial image | 0.476 s |
| Prepare and emit the initial image | 0.245 s |
| Discover the combined placement | 0.062 s |
| Resume the core and resolve helpers | 1.195 s |
| Finish late optimizations after placement | 0.909 s |
| Prepare and emit the placed image | 0.431 s |
| Coordinate placement and check the proposal | 0.027 s |
| Remaining work | 0.230 s |

The single cross-call proposal still reduced the image from 9,904 to
9,427 bytes. Evaluation took 2.569 s with zero callee tail retries. The
11 late cleanup preservation replays across the two images took 155 ms.
The [measurements](measurements.json) also split the late optimizations
by family for each image.

## How much work repeats

A separate run compared complete typed MIR values. Identity for callee
analysis also includes the exit policy and origin. Verification includes
phase, binding readiness and origin. Emission includes origin, physical
memory mode and the complete ordered list of reference programs. Each
timed run matched the census by request order, key and enclosing call path.

| Request | Calls | Distinct inputs | Own time | Own time after first occurrence |
|---|---:|---:|---:|---:|
| Source-home summaries | 25 | 10 | 635 ms | 382 ms |
| Rewrite summaries | 55 | 25 | 616 ms | 335 ms |
| Pre-emission verification | 38 | 17 | 308 ms | 171 ms |
| Other verification | 13 | 11 | 47 ms | 9 ms |
| Emission without physical memory | 48 | 14 | 258 ms | 181 ms |
| Emission with physical memory | 32 | 29 | 247 ms | 20 ms |

The [emitter](../../../src/mir6502/emit.rs) saw only 17 distinct main MIR
programs but 43 distinct requests with their reference inputs. All 480
inner layout probes together took 305 ms. The 80 emission requests
include verification and callee analysis when quoted at 1.191 s inclusive.
Counting that entire interval as layout cost would overstate the opportunity.

Equal inputs can belong to independent candidates or replays. The last
column measures time spent on repeats. It does not establish that a cached
answer is valid across owners, or that lookup and retention are free.
After the pre-home change, measure how often adjacent late selectors can
share one immutable input while preserving their own physical proofs.

## Reproduction

The generators below expect the eager constructor. Use the compiler and
scripts at `9bda4c24` with the recorded local changes to repeat this
experiment. The [build counter](../6502-lazy-prehome/census.py) supports
both the eager and lazy versions.

The measurements used an Apple M1 Pro on macOS, Rust 1.99.0 and policy D
with modern entry-reachable TN, optimized NIR and the cartridge runtime.
The tree at `3798cc49` included local compiler changes from the previous
qualification. Check the source, input and result match flags before
comparing measurements from another checkout.

Run from the repository root with a fresh scratch directory outside the
checkout. The [profile generator](instrument.py) extends the
[earlier timers](../6502-tn-reprofile/instrument.py) with
[per-request and field observations](observations.rs). Use the
[comparison driver](../6502-analysis-reuse/driver.py) to check each build
with tracing enabled and disabled. All timed runs disable tracing and
check the reference XEX outside the measured interval. The six profiling
pairs and four [control pairs](../6502-compile-time/pairs.py) each warm
the binaries before timing. The equality census is untimed.

```sh
set -eu
out=$(mktemp -d)
bench=docs/benchmarks/6502-tn-post-scheduling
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
build_driver delayed "$out/control-tree/Cargo.toml" "$out/release.rs" delayed
"$out/release" "$out/base" D TN cart
"$out/check" "$out/verified" D TN cart
"$out/delayed" "$out/variant" D TN cart
TN_COMPARE_INPUTS=1 "$out/profile" "$out/base" D TN cart time > "$out/equal.json"
"$out/release" "$out/base" D TN cart time > "$out/warm.json"
for i in 1 2 3 4 5 6; do
  if [ $((i % 2)) -eq 1 ]; then set -- release profile; else set -- profile release; fi
  for arm in "$@"; do
    "$out/$arm" "$out/base" D TN cart time > "$out/$i-$arm.json"
  done
done
python3 -B docs/benchmarks/6502-compile-time/pairs.py "$out/base" \
  "$out/release" "$out/delayed" --cases TN > "$out/control.json"
python3 -B "$bench/summarize.py" "$out" > "$out/measurements.json"
```

The [summarizer](summarize.py) checks artifact equality and call counts,
then computes each timing row per run before taking its median. The field
timers cover construction only. The end-to-end control also captures changes
in allocation and destruction costs and uses a separate paired baseline.
The two measurements need not give identical savings.
