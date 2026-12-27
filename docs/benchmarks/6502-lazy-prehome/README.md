# MIR6502 lazy pre-home analysis

Optimized cartridge TN at `$2C00` compiled in **3.662 s** on the reference
Apple M1 Pro, below the four-second target in the
[implementation plan](../../archive/implementation-plans/mir6502/MIR6502_LAZY_PREHOME_ANALYSIS_IMPLEMENTATION_PLAN.md).
The median fell by **34.0%**. The compiler produced the same 9,427-byte
image and made the same optimization decisions. The
[follow-up TN profile](../6502-tn-post-lazy/README.md) measures the
remaining work and tests repeated verification between late selectors.

## Release measurements

| Program | Eager | Final | Time reduction | Saved per pair | Peak RSS in MiB, eager → final |
|---|---:|---:|---:|---:|---:|
| TN | 5.549 s | 3.662 s | 34.0% | 1.870–1.910 s | 90.8 → 87.9 |
| SORT | 1.642 s | 1.189 s | 27.6% | 0.444–0.454 s | 34.5 → 33.2 |
| Dijkstra | 0.382 s | 0.215 s | 43.9% | 0.166–0.169 s | 24.6 → 23.9 |

The final group measured both builds on macOS with Rust 1.99.0. Each
group warmed the drivers once per program and reversed their order after
each of four serial rounds. Times are medians from loading the source
through packaging the XEX. Each untraced run checked the reference image
after timing. Peak RSS is the largest whole-process reading from
`/usr/bin/time -l` in the four rounds.

| Slice and commit | Change | TN, seconds | SORT, seconds | Dijkstra, seconds |
|---|---|---:|---:|---:|
| A `6655badd` | Reaching definitions | 5.589 → 4.332 | 1.647 → 1.385 | 0.382 → 0.277 |
| B `03e2f670` | Temporary and home liveness | 4.316 → 3.899 | 1.382 → 1.269 | 0.279 → 0.246 |
| C `da94c6f6` | Parameter availability, use-def and dominance | 3.899 → 3.662 | 1.268 → 1.189 | 0.244 → 0.215 |

Each row remeasured its predecessor. The final group also included the
eager compiler at `ae31f1d9`. Every slice improved every pair for all three
programs. Deferring reaching definitions alone saved about 1.26 s on TN.

## Work avoided

The [snapshot](../../../src/mir6502/analysis/prehome.rs) still validates
the control-flow graph immediately. Each accessor builds its result once
on first use. Edits and retries start with fresh cells even if the routine
ID and generation are reused.

| Pre-home work per compilation | TN | SORT | Dijkstra |
|---|---:|---:|---:|
| Snapshots | 8,679 | 2,220 | 554 |
| Reaching definitions | 845 | 207 | 66 |
| Temporary liveness | 0 | 0 | 0 |
| Home liveness | 0 | 19 | 0 |
| Parameter register availability | 20 | 9 | 0 |
| Use-def index | 873 | 224 | 73 |
| Dominance | 863 | 209 | 68 |
| **Six analyses, eager → final** | **52,074 → 2,601** | **13,320 → 668** | **3,324 → 207** |
| Machine liveness, already lazy | 5 | 1 | 5 |

A separate scratch build counted snapshots, first queries of each field
per snapshot and actual constructor calls. Snapshot and query counts
matched across all four builds. Each deferred analysis ran exactly as
often as its field was first queried. TN avoided 49,473 computations
(95.0%) with the same rewrite schedule.

## Correctness

All three slices matched the eager compiler on cartridge TN. The final
build matched all [13 release cases](../6502-analysis-reuse/README.md#comparison-procedure)
byte for byte across the XEX, complete output including maps and
relocations, trace events and decision report. The driver also checked
traced and untraced output for equality. TN retained three core runs,
one placement continuation, zero callee tail retries and the accepted
9,904 → 9,427 byte placement. There were still 11 preservation replays,
80 emission invocations and 480 inner probes.

The [seven new tests](../../../src/mir6502/analysis/prehome_tests.rs)
cover eager CFG errors, unused cells, independent queries, edits that
reuse IDs, stale program points and proof failures at joins, across
calls and on live pointer bytes. The rewrite tests also exercise
fixed-point discovery, applied rewrites, blocked candidates and replay.
An export of `da94c6f6` without local edits passed 32 focused pre-home,
rewrite context and driver tests.

| Backend qualification | Passed |
|---|---:|
| MIR6502 library | 1,721 |
| MIR6502 and MADS integration across 38 targets | 206 |
| Additional MADS reconstruction and relocation | 16 |
| Direct comparison corpus generation | 1 |
| VM runtime | 583 |
| Additional measured-image VM checks | 3 |

The suites used their normal ignore lists plus the extra tests above.
Coverage included raw and optimized NIR, cartridge and standalone runtimes,
ABI checks and LF and CRLF fixtures. The measured-image tests used the
new placement images for SORT and standalone TNDBG. The
[corpus generator](../../../src/mir6502/materialize/captured_compare_measurements.rs)
regenerated 128 files, including 32 XEX images, before the
[TN search and print checks](../../../tools/vm-runtime-tests/tests/direct_comparison_measurements.rs).
Running the counter generator on LF and CRLF versions of all four
constructors produced matching Rust after normalizing paths and host
line endings.

## Reproduction

The [measurements](measurements.json) include revisions, per-run times,
peak memory and SHA-256 hashes of the inputs, artifacts and locally
modified source files used in all four builds. Each source fingerprint
hashes the sorted lines `<path> <sha256>\n` for all Rust files under `src/`.
The eager fingerprint matches the [previous profile](../6502-tn-post-scheduling/README.md).
A clean checkout lacks the recorded local changes. Establish a fresh
baseline if the fingerprints differ.

1. From each source root, generate a [comparison driver](../6502-analysis-reuse/driver.py)
   and link it to that build's uninstrumented release library using the
   [release build commands](../6502-tn-post-scheduling/README.md#reproduction).
   Use the names `eager`, `a`, `b` and `c` in commit order.
2. Follow the [13-case procedure](../6502-analysis-reuse/README.md#comparison-procedure)
   for the eager and final builds. Run policy D cartridge TN for A and B
   too. Use separate output directories and compare the four files per
   case directly, including trace IDs.
3. Run [pairs.py](../6502-compile-time/pairs.py) with the eager image
   directory followed by the executable paths. Use three groups in order,
   `eager a`, `a b` and `eager b c`. Leave the default cases selected.
4. Collect counters separately. From each source root, run the current
   [census.py](census.py) with a new directory outside the checkout.
   The script copies the compiler sources and instruments each constructor
   and first query. The `time` argument selects one untraced compilation
   and a byte check against the reference image. The driver prints counts
   as JSON and omits zero entries.

For example, set `census` to the absolute script path and `images` to the
eager image directory. Use a fresh target directory for this build.

```sh
out=$(mktemp -d)
python3 -B "$census" "$out/tree"
export CARGO_TARGET_DIR="$out/target"
CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=0 \
  cargo build --locked --lib --manifest-path "$out/tree/Cargo.toml"
lib="$CARGO_TARGET_DIR/debug"
rustc --edition 2024 -O "$out/tree/driver.rs" -L dependency="$lib/deps" \
  --extern actionc="$lib/libactionc.rlib" \
  --extern serde_json="$(find "$lib/deps" -name 'libserde_json-*.rlib' | head -1)" \
  -o "$out/count"
for program in TN Sort Dijk; do
  "$out/count" "$images" D "$program" cart time
done
```
