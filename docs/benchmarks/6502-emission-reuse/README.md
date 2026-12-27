# MIR6502 verification and emission reuse

> **Historical evidence.** See the [follow-up results](../6502-emission-study/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

22 December 2026 · [After inlining](../6502-inlining-cost/README.md)
· [Earlier TN experiment](../6502-tn-post-lazy/README.md#verification-experiment)

**Start with layout reuse inside one immutable `PreEmission`.** Then
carry a successful check and its layout to the next selector when the
pipeline can transfer the exact selected program. Of the 66 layout matches
on Mr. Robot, 50 occur within individual selectors. TN has 42 such
matches out of 58. All 16 verification matches in each experiment
cross a selector boundary.

## End-to-end results

Median seconds for optimized MIR6502 builds. All reuse experiments ran
in disposable copies of the compiler. Production behavior is unchanged.

| Mode | Mr. Robot practice, standalone $3000 | TN, cartridge $2C00 |
|---|---:|---:|
| Release | 6.517 s | 3.662 s |
| Instrumented, all work enabled | 6.519 s | 3.656 s |
| Verification reuse | 6.151 s | 3.348 s |
| Verification and exact emission reuse | 5.969 s | 3.236 s |
| Verification and layout reuse | **5.690 s** | **3.110 s** |

Reusing verification and layout reduced elapsed time by **12.7%**
on Mr. Robot and **15.1%** on TN compared with release. All 10
comparisons favored this combination over full emission reuse. The
verification-only control saved 366 ms and 314 ms respectively.
The earlier TN study measured 9% with a different compiler revision.

Both the [workspace](identity.json) and [clean source](clean.json) gave
the same request and reuse counts. Each variant matched its own release
XEX and assembly listing byte for byte. All probe modes also matched the
complete `CodegenOutput` debug dump, including relocations, proofs,
optimization records and maps. Mr. Robot produced 13,024 bytes in the
workspace and 12,948 in the clean tree. TN produced 9,427 bytes in both.
Only workspace runs contributed timings.

## Where the time goes

Each entry gives **requests / distinct inputs** and time spent on
occurrences after the first. These matches span the whole compile,
including independent trials. Their time is an upper bound for eliminating
exact duplicates of these requests.

| Request | Mr. Robot | Repeat time | TN | Repeat time |
|---|---:|---:|---:|---:|
| Bound pre-emission check | 52 / 21 | 698 ms | 38 / 17 | 410 ms |
| Other verification | 23 / 19 | 72 ms | 13 / 11 | 34 ms |
| Emission without physical map | 53 / 21 | 251 ms | 48 / 14 | 175 ms |
| Emission with physical map | 48 / 36 | 113 ms | 32 / 29 | 19 ms |
| **Total** | **176 / 97** | **1,135 ms** | **131 / 71** | **638 ms** |

Verification includes any callee analysis it invokes. The emission
timer starts after verification. [Layout and branch relaxation](../../../src/mir6502/emit.rs)
accounted for 729 of 921 ms in Mr. Robot and
373 of 490 ms in TN, already included in emission.
Ordinary compiler traces confirmed 101 and 80 emission invocations,
with 808 and 480 inner probes respectively.

### What two adjacent selectors can reuse

| Match | Mr. Robot | TN |
|---|---:|---:|
| Verification within one selector | 0 | 0 |
| Verification from its predecessor | 16 (389 ms) | 16 (324 ms) |
| Exact emission within one selector | 18 (141 ms) | 24 (123 ms) |
| Exact emission from its predecessor | 14 (120 ms) | 10 (55 ms) |
| Layout within one selector | 50 (360 ms) | 42 (195 ms) |
| Layout from its predecessor | 16 (115 ms) | 16 (75 ms) |

**Most adjacent rechecks follow a successful rewrite.** The previous
selector changed the MIR on 14 of Mr. Robot’s 16 matches (373 ms)
and 11 of TN’s 16 (237 ms). The next selector verified precisely
the program the previous one had already checked. Keeping a proof only
when a pass makes no change would miss these cases.

**One layout serves several consumers.** There were only 21 distinct
program and origin pairs for Mr. Robot’s 101 emissions and 17 for TN’s 80.
Within the measured windows, every exact emission match also matched a
layout. Sharing the layout covered 34 more requests on Mr. Robot and
24 more on TN because the map mode or the reference programs differed.
The times for layout and exact emission overlap.

For example, [TN events 152–164](tn.csv) follow proposal 21 through
[word-load sharing](../../../src/mir6502/materialize/word_load_sharing.rs).
The selector measures its cost, replays it against program 20’s references,
measures cost again and computes the packaged image size. Checked ranges
then asks for the physical map using program 21’s own references. Late
cleanup adds references from earlier decisions. The layout stays the same.
A physical map computed for the first replay cannot stand in for all three.

**Sharing layout removes most of the cost of repeated emission.** Within
selectors, [cost measurement](../../../src/mir6502/materialize/address_values.rs)
repeated 6 times on Mr. Robot and 8 times on TN. Every
[image-size request](../../../src/mir6502/pre_emission.rs) repeated
a plain emission, 12 times on Mr. Robot and 16 on TN. Including
adjacent matches, the 26 and 31 reusable plain emissions took about
16 ms per build beyond layout. This excludes the consumer’s own
work after emission.
Routine growth and packaged load size still answer different questions.

## Recommended sequence

The [design study plan](../../archive/implementation-plans/mir6502/MIR6502_EMISSION_DESIGN_STUDY_PLAN.md)
will compare this approach with eliminating emission requests at their
call sites and computing exact sizes without producing an image.

1. Keep a successful layout and branch plan with one immutable program
   and origin. Start with untraced measurement requests inside a selector.
   Rebuild all reference-dependent maps and run every replay. Preserve
   request budgets, diagnostics and the final artifact trace.
2. Define ownership across [selector boundaries](../../../src/mir6502/mod.rs)
   before transferring verification. Move the checked baseline or accepted
   proposal intact. Recheck after edits, partial restoration, placement
   changes or any uncertain handoff. An equal clone alone gives no authority
   to reuse a proof.
3. Reprofile before adding cost or emission caches. Keep independent
   candidates, placement attempts and finalization separate. The controls
   cover two successful workloads. Production changes also need rejection,
   rollback, diagnostics, trace, ABI and VM regression coverage.

## What the controls tested

The [current verifier](../../../src/mir6502/pre_emission.rs) already
remembers a successful check for the lifetime of an immutable borrow.
That avoided 70 checks on Mr. Robot and 57 on TN. The counts above
include only checks that still ran.

The [probe](probe.rs) compares entire typed programs in one compilation.
It uses independent keys for three kinds of work.

| Result | Additional inputs beyond the complete MIR |
|---|---|
| Verification | Origin, phase and whether bindings are ready |
| Object layout and branch relaxation | Origin |
| Emission | Origin, physical memory mode, ordered reference programs and a fresh emitter |

For timing, the controls remember successes in the current
[selector](../../../src/mir6502/late_cleanup/preservation.rs). At exit
they keep at most one entry, for the returned program. The next selector
must receive that same value. A selector making no requests breaks the
chain. Each placement starts empty. Checks outside these windows,
other verification phases, replay decisions and final emission still run.

- `verify` skips only successful, bound pre-emission checks.
- `images` adds reuse of the complete emitter state and emission summary.
  Each consumer still finishes relocations and computes its own costs or
  packaged size.
- `layout` starts from `verify` and shares the converged object layout
  and relaxed branch plan. It runs the rest of every emission, including
  reference processing, physical maps, storage proofs and instruction writing.
- `check` executes every proposed hit again. It requires fresh verification
  to succeed and compares the typed plans, emitters and summaries for
  equality. The experiment requires diagnostic-free layout and disabled tracing.

Full program comparisons and cloning are included in the control timings.
Their use here measures an opportunity. The [existing ownership
rules](../../archive/implementation-plans/mir6502/MIR6502_ANALYSIS_REUSE_IMPLEMENTATION_PLAN.md#reuse-boundaries)
expire verification at the end of the borrow and require fresh emission.
Changing either rule needs an explicit ownership design.

## Measurement and reproduction

The measured [workspace](identity.json) was based on `d911d3a9` with
local compiler edits, including a change to the verifier. On an Apple
M1 Pro with macOS 15.8.2 and Rust 1.99.0, the
[runner](run.py) warmed each mode and timed five serial rounds of
fresh CLI processes, rotating each mode through every position. Each
timing includes source loading through XEX writing. The runner compared
each XEX outside the timer. Listing and detailed output checks ran
separately. The [raw times](timing.csv) include child CPU time.

A separate untimed `census` assigned IDs by structural equality.
The `profile` runs recorded request timings without retaining programs.
The [summary](summarize.py) checks call sites, phases, binding state,
origins, physical mode, reference counts and selector boundaries against
the census. It also checks the predicted reuse counts against the
controls. Each interval in the tables is the median of per-run sums.
Rounding and medians are independent.

In the [Mr. Robot](robot.csv) and [TN](tn.csv) request logs, `stage`
increments when a preservation record is created. Program IDs are local
to a workload. `local` and `prior` indicate reuse inside a selector and
from its immediate predecessor. `forward` would require carrying evidence
through intervening selectors that returned the input unchanged. The
controls leave those requests intact. `repeat` covers all other matches
after the first occurrence. `nsN` includes `layout_nsN` for emissions.

To inspect the saved measurements, run
`python3 -B docs/benchmarks/6502-emission-reuse/summarize.py`.
To collect a fresh baseline, run the following from the repository root
with Python 3.9 or later on a Unix host. The [instrumenter](instrument.py)
copies `src` into a disposable tree and links the other build inputs.

```sh
bench=docs/benchmarks/6502-emission-reuse
out=$(mktemp -d)
python3 -B "$bench/instrument.py" "$out/tree"
cargo build --locked --release --bin actionc
CARGO_TARGET_DIR="$out/target" cargo build --locked --release \
  --manifest-path "$out/tree/Cargo.toml" --bin actionc
python3 -B "$bench/run.py" "$out/results" target/release/actionc \
  "$out/target/release/actionc"
python3 -B "$bench/summarize.py" "$out/results"
```

Use `--check-only` on the runner to restrict a fresh run to output and
count checks. For an independent count of actual emission invocations
and inner probes, use the ordinary compiler with the
[trace settings](../6502-inlining-cost/README.md#reproduction).
