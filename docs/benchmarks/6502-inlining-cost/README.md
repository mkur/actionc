# MIR6502 inlining cost

22 December 2026 · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_INLINING_COST_IMPLEMENTATION_PLAN.md)
· [Selection contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)

The optimized standalone Mr. Robot practice build at $3000 needed **five
core materializations, down from thirteen**. It still produces the same
13,024-byte workspace XEX and 12,948-byte clean XEX.

## Compilation time

The [paired release measurements](timing.csv) show a **34% reduction**
in end-to-end compile time. The CLI comparison includes source loading
through XEX writing. The separate backend comparison uses the final
compiler with identical optimized NIR and changes only
`enable_small_leaf_inlining`. It includes XEX packaging.

| Mr. Robot practice, standalone | Median elapsed seconds | Median CPU seconds |
|---|---:|---:|
| CLI before | 10.046 | 10.043 |
| CLI after | 6.592 | 6.589 |
| Final backend, inlining disabled | 6.163 | 6.163 |
| Final backend, inlining enabled | 6.207 | 6.207 |

Both experiments used the workspace on an Apple M1 Pro after qualification
finished, without tracing or listings. Warm both settings once, exclude
iteration zero and alternate order across three serial pairs. Check every
XEX against the same reference outside the timed interval.

The enabled backend took about 0.7% longer than the disabled control, inside
the 10% target. The remaining difference is about 44 ms. With no rejected
groups reaching full materialization on this workload, the optional
caller-local experiment in slice 5 was unnecessary.

## What changed

The [selector](../../../src/mir6502/materialize/inlining.rs) retains the
last winning program, including helper order and checkpoint state. The old
final pass reconstructed that same program. A request for detailed or
aggregate peephole reports still replays the winner so speculative trials
stay silent.

The [growth estimate](../../../src/mir6502/materialize/inlining_cost.rs)
uses the current emitted body. It covers automatic single-byte calls
with a direct global load for A and a bound result. Count ordinary calls
to the emitted entry and require the count to match the group. Exclude
entry and return overhead, then credit each site three bytes for the call
and six for a possible store and reload. Keep a further two bytes per
site for a short branch that might disappear.

Only an estimate **above** the remaining allowance plus that margin can
skip a trial. The trial slot stays consumed. This heuristic can miss a
profitable expansion on unseen code. It can never authorize one. Explicit
`INLINE`, uncertain estimates and close decisions still use full costing.

## Mr. Robot

The [trace counters](work.csv) separate the two savings. The original
run used `30f0072d`. Reuse alone used `b411fdc0`. The filtered build used
`1715fd3a`. All three used the same pending workspace edits. For the
original run, count core attempts under their enclosing inline attempts.
The later versions count this work even when the trace journal fills up.

| Work | Original | Reuse | Reuse and filter |
|---|---:|---:|---:|
| Materialize the initial program | 2 | 2 | 2 |
| Try three groups | 6 | 6 | 0 |
| Replay the winner | 2 | 0 | 0 |
| Parameter placement and byte products | 3 | 3 | 3 |
| **Total core runs** | **13** | **11** | **5** |
| Rewrite analysis builds | 64,385 | 54,671 | 25,527 |
| Emission requests | 112 | 110 | 101 |

The [verification and emission audit](../6502-emission-reuse/README.md)
examines the remaining 101 requests and compares reuse across late selectors
on Mr. Robot and TN.

Each group below targets `PLAY.Ladder`. During the measurement slice
(`f9390285`) the compiler recorded the estimate, expanded each group
and measured its actual cost. Each trial involved two core runs because the
compiler also compared two ways of generating byte comparisons.

| Caller | Sites | Allowance | Margin | Estimated growth | Measured charge |
|---|---:|---:|---:|---:|---:|
| Climb | 4 | 128 | 8 | 144 | 196 |
| Jump | 1 | 32 | 2 | 36 | 57 |
| Walk | 1 | 32 | 2 | 36 | 46 |

## Checking for missed wins

The [32 small programs](cases.csv) produced [74 group decisions](decisions.csv)
with the modern profile, standalone at $3000 and cartridge at $30EF.
Of 48 estimates, none exceeded the actual charge. The filter skipped
26 growth rejections. All 26 applied decisions across both runtimes kept
their original charges and cycle estimates. The remaining 22 decisions
retained their original rejection reasons. For example, the `prefer`
case grew by 47 bytes and still saved an estimated eight cycles on
standalone. The requested expansion remained eligible for full costing.

The [separate validation set](holdout.csv) varies eight leaf bodies and
four callers across 32 origins. The filter avoided 20 rejected trials
and kept all 12 wins. All 32 listings and executable identities matched.

The [54 paired builds](images.csv) cover the [existing corpus](../6502-byte-products/images.csv)
with the [Lander updates](../6502-byte-products/replay-changes.csv).
Each row gives the common SHA-256 digests of the before and after files.
Both XEX bytes and assembly listings matched in all 27 clean builds and
all 27 workspace builds. The [automatic](../../../tests/fixtures/leaf_inline.act)
and [requested](../../../tests/fixtures/inline_requested.act) fixtures,
both [Q4.12 Mandelbrot builds](../../INLINE_Q4_12_VALIDATION.md) at $2000
and TN at $2C00 also kept their previous listings, executable identities
and selected groups on both runtimes. TN still uses three core runs.

Release qualification passed 1,766 MIR6502 library tests and 206
MIR6502 and MADS integration tests in the workspace. A clean export
passed 618 tests across the 141 test binaries in the 6502 VM crate.
The host harness reported 29 ignored tests and the VM harness 16.
Coverage includes [trace ownership and LF/CRLF inputs](../../../tests/mir6502_phase_trace.rs),
[diagnostic reports](../../../tests/mir6502_leaf_inline_cli.rs),
the 16-trial boundary and rollback after a rejection.

## Reproduction

Use the [practice module path](../../../samples/mr-robot/README.md#build-and-test)
and the [corpus build settings](../6502-byte-products/README.md#reproduction-and-checks).
Compare each tree against its own reference. For counters use
`actionc-emit` with `--profile modern --backend mir6502 --emit-listing`
and `--trace-routine r0 --trace-mir6502 <fresh-directory>`. Read
`manifest.json` for aggregate work. Pair `inline-growth-estimate` and
`inline-selection` in the same attempt by caller and callee ID. Blank
estimate fields in the tables indicate that the filter abstained.
