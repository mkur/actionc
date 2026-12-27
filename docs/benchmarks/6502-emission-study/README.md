# MIR6502 emission study evidence

22 December 2026 · [Design recommendation](../../MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
· [Study plan](../../archive/implementation-plans/mir6502/MIR6502_EMISSION_DESIGN_STUDY_PLAN.md)

* [Accounting](ACCOUNTING.md) explains the [181 requests](requests.csv) and
  [50 late selector invocations](selectors.csv). [Work](work.csv) separates actual
  byte writes, counting walks and branch updates.
* [Serial timings](timing.csv) contain paired observations. [Qualification](qualification.csv)
  records SHA-256 identities, final sizes and work with the most aggressive exact variant.
* [Predictions](PREDICTIONS.md) covers [late rewrites](predictions.csv) and
  [whole-image trials](trials.csv), including abstentions.

## Controls

Workspace based on `6fa4746d`, macOS 15.8.2, Apple M1 Pro, rustc 1.99.0, Python 3.15.3.
The [input and result identities](../6502-emission-reuse/identity.json) of both workspace
primaries match the previous study. Hashing sorted `src/**/*.rs` path and SHA-256 pairs
as in the [previous runner](../6502-emission-reuse/run.py) gives
`0c165480f6728b314fcd04b79b13dae3ada3cd3589ae44b00934875f66edf793`.
The uncommitted source is not part of this study patch. A clean archive of `6fa4746d`
gives `997b1b3e405fd1c3d1a22a3f64036f84f2ee6b895bd2c54bf6e87fa5231c1a71`.
Its Robot image is 12,948 bytes versus 13,024 in the workspace. TN is 9,427 in both.
Request, hit and walk counts agree on both trees. Each tree uses its own control.
Only the workspace contributes timings or prediction data.

| Mode | Additional work replaced relative to previous row |
|---|---|
| release | Unmodified compiler |
| base | Disposable probe with all original work enabled |
| plain | Save a plain measurement within the same borrowed input. Use payload length after fixup validation for strict XEX comparisons. |
| joint | Also share that measurement with map requests. Construct the map for the actual references on demand. |
| count | Count bytes in layout and measurement passes using the tracked emitter. Retain bytes for the inline evaluator and complete executables. |
| record | Within each fixed deferred-base iteration record offsets once and revisit conditional tails during branch relaxation. |

This is a sequence of nested controls. The marginal comparison for counting is joint,
and the one for recording is counting. There is no transfer of evidence across
selectors. The cache deliberately clones emitter state for callers that still finalize.
A production API could return a much smaller result. The disposable installer, hooks,
cache and branch replay are in [instrument.py](instrument.py), [study.rs](study.rs)
and [measure.rs](measure.rs). The separate [prediction installer](predict.py) is never
used for timing.

## Serial results

Six rotated rounds per program, one fresh process per compile after warmup.
Each mode occupied each position once. The first four primary rounds ran together.
Rounds five and six overlapped a separate build, so both complete rounds were
discarded and repeated after a fresh warmup with no concurrent builds or tests.
The two small cases ran in that second session. [timing.csv](timing.csv) contains
only the 144 retained observations. Use [times.py](times.py) to summarize them.
CPU is user plus system. RSS is each child's maximum resident set.

| Program | Mode | Median wall s | Range s | Median CPU s | Median / largest peak MiB |
|---|---|---:|---:|---:|---:|
| Robot | release | 6.424 | 6.384–6.684 | 6.421 | 105.2 / 117.1 |
| | base | 6.461 | 6.411–6.653 | 6.457 | 108.3 / 124.9 |
| | plain | 6.287 | 6.267–6.512 | 6.284 | 106.6 / 113.5 |
| | joint | 6.072 | 6.022–6.297 | 6.065 | 105.8 / 126.4 |
| | count | 6.056 | 6.019–6.356 | 6.050 | 110.5 / 113.2 |
| | record | 5.955 | 5.893–6.202 | 5.952 | 103.3 / 113.1 |
| TN | release | 3.613 | 3.586–3.762 | 3.610 | 87.7 / 90.4 |
| | base | 3.623 | 3.592–3.862 | 3.620 | 87.5 / 98.6 |
| | plain | 3.486 | 3.476–3.627 | 3.484 | 85.2 / 90.3 |
| | joint | 3.416 | 3.396–3.527 | 3.411 | 87.1 / 88.1 |
| | count | 3.409 | 3.386–3.540 | 3.406 | 88.3 / 93.5 |
| | record | 3.351 | 3.333–3.490 | 3.349 | 82.6 / 87.0 |

Positive numbers are savings in milliseconds. Each cell gives median **paired**
wall / CPU difference and the number of faster wall times out of six. Medians
of differences can differ from differences of medians.

| Change | Robot | TN |
|---|---:|---:|
| release → plain | 142 / 130 · 6 | 131 / 123 · 6 |
| release → joint | 362 / 365 · 6 | 203 / 204 · 6 |
| release → count | 361 / 350 · 6 | 204 / 209 · 6 |
| release → record | 484 / 481 · 6 | 259 / 260 · 6 |
| plain → joint | 233 / 240 · 6 | 79 / 80 · 6 |
| plain → count | 231 / 234 · 6 | 90 / 90 · 5 |
| plain → record | 332 / 341 · 6 | 138 / 138 · 6 |
| joint → count | −2 / 0 · 2 | 6 / 5 · 5 |
| joint → record | 117 / 113 · 6 | 61 / 60 · 6 |
| count → record | 119 / 133 · 6 | 56 / 56 · 6 |

CIRCLE.DM1 cart stayed around 128–129 ms. Joint beat plain once in six,
losing a median 0.4 ms. ALLOCATE cart went from 128 to 122 ms with joint
and 121 ms with record. Treat differences below a millisecond cautiously.
These measurements describe this host and source tree.

### Reading work.csv

* `requests` counts logical invocations. `hits` counts restored snapshots.
  `full` counts whole candidates encoded into bytes, including those later discarded.
  `sized` counts top-level measurements that only advance positions.
  `probes` includes both full inner walks and `replays`. Thus
  `full_walks = full + sized + probes − replays`. `visits` counts routine bodies lowered
  on full walks. Replays still visit block descriptors and lower `branch_tails`.
  `byte_buffers` counts passes producing instruction buffers, including inner probes,
  excluding copies of existing data. It is not an allocation count.
* `iterations` counts deferred-layout rounds. Maps, finalizations and actual XEX
  packages are counted separately through selection, excluding CLI serialization.
  The exclusive timers cover verifier bodies, layout including probes, map construction,
  the final instruction walk, relocation finalization and packaging. Setup, restoration,
  destruction, other proofs and selection do not all fall inside these timers.
  Request latency includes nested work. Never add it to the exclusive totals.
* Control counters are from `base:ref`. Variant counters are from `:check`, with
  reference recomputation excluded from counters and function timers. Diagnostic
  runs include logging, cloning and some concurrent processes. Use times from those
  runs only to locate work. The separate serial timings omit logging, recomputation,
  listings, traces and predictions.
* The 28 workspace cases have 543 immutable selector inputs. **281** only requested
  a physical map, including eight in each primary (272 and 189 ms of total request
  time respectively). These inputs gain nothing from saving a snapshot or eagerly
  building extra cost tables. `map_only_ns` measures the entire request, not the
  marginal cost of that snapshot. No owner requested more than one map. This does
  not imply one reference set per structurally equal program.

### Qualification

All four alternatives were checked on all 28 workspace builds, including both runtimes
for Robot, TN, ALLOCATE, CIRCLE, SORT, PMG, KALSCOPE, Boing and Lander. Across 1,110
requests per mode, the probe independently reran the original path after each request.
It checked diagnostics, summary including block ranges and physical facts, layout,
branch plan, machine ranges, position, fixup results and relocations. Counted results
omit the byte vector. Actual selected vectors, XEX, listing, stderr, owner and request
sequence, verifier results and complete debug-formatted `CodegenOutput` still had to
match. There were 419 hits, 613 sizing calls and 78 full candidates in record mode.

For each primary on both trees and both `prefer` controls, complete production and
record-mode trace event files and listing output matched byte for byte. Disabled,
complete and zero-byte-budget traces produced the same selected output and request
signatures. The manifest must report truncation for the last case. The production
trace counts logical requests. The extra study counters describe actual work.
Per-request equality is checked on the ordinary path. The full trace comparison
covers intermediate decisions on the traced subset.

The [extra inline control](inline.py) kept a 47-byte growth for estimated savings
of eight cycles at $3000 standalone and nine at $30EF cart. The [focused tests](test.sh)
include [branch and patch boundaries](boundaries.rs), self-enabling shortening, ZP
and absolute addressing, deferred movement, helper calls, machine blocks, historical
references, partial rollback, ties and local growth with whole-image savings.
The disposable record build passed 150 focused library tests, the real
[whole-image growth regression](../../../tests/mir6502_cross_call_homes.rs)
and two opt-in MADS LF/CRLF reconstruction and relocation tests. Three other
opt-in tests (an exhaustive arithmetic check and two benchmark exports) were
outside the study. No experimental path selected different code. No new cycle or VM comparison was
needed for a changed artifact.

## Reproduction

Use an external temporary directory and a fresh output directory for traces.
These POSIX runners use `wait4`. The installers copy source and link data and
build inputs. Run from the measured checkout. The order below keeps builds and
correctness runs out of the serial measurements.

```sh
set -eu
bench="$PWD/docs/benchmarks/6502-emission-study"
out=$(mktemp -d)
build_study_compiler() {
    CARGO_TARGET_DIR="$2" cargo build --locked --release \
        --manifest-path "$1/Cargo.toml" --bin actionc --bin actionc-emit
}
python3 -B "$bench/instrument.py" "$out/probe"
python3 -B "$bench/predict.py" "$out/predict"
build_study_compiler "$PWD" "$out/release"
build_study_compiler "$out/probe" "$out/probe-target"
build_study_compiler "$out/predict" "$out/predict-target"
release="$out/release/release"
probe="$out/probe-target/release"
python3 -B "$bench/run.py" "$out/work" "$release" "$probe" \
    release:ref,base:ref,plain:check,joint:check,count:check,record:check --cases all
python3 -B "$bench/run.py" "$out/work" "$release" "$probe" \
    release:trace,record:trace,record:truncated
python3 -B "$bench/run.py" "$out/work" "$release" "$out/predict-target/release" \
    base:predict --cases all
python3 -B "$bench/inline.py" "$out/extra" "$release" "$probe" \
    release:ref,base:ref,record:check,release:trace,record:trace,record:truncated --cases all
python3 -B "$bench/ledger.py" "$out/work"
CARGO_TARGET_DIR="$out/test-target" sh "$bench/test.sh" "$out/test"
mkdir "$out/source"
git archive 6fa4746d | tar -xf - -C "$out/source"
(
    cd "$out/source"
    python3 -B "$bench/instrument.py" "$out/clean-probe"
    build_study_compiler "$PWD" "$out/clean-target"
    build_study_compiler "$out/clean-probe" "$out/clean-probe-target"
    python3 -B "$bench/run.py" "$out/clean" "$out/clean-target/release" \
        "$out/clean-probe-target/release" \
        release:ref,base:ref,record:check,release:trace,record:trace,record:truncated
)
python3 -B "$bench/results.py" "$out"
python3 -B "$bench/run.py" "$out/work" "$release" "$probe" time \
    --cases robot-standalone,tn-cart,circle-dm1-cart,allocate-cart
python3 -B "$bench/times.py" "$out/work/timing.csv"
```

The ledger intentionally checks the earlier workspace census and identities. On
a clean-only tree use the clean subcommand sequence and compare with the clean
rows in `qualification.csv`. Regenerate the census first to study different inputs.
