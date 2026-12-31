# Incremental validation of late MIR6502 rewrites

30 December 2026 · Modern Atari 6502 · Standalone · Apple M4 Pro
· [Design](../../MIR6502_INCREMENTAL_REWRITE_VALIDATION_DESIGN.md)
· [Implementation plan](../../MIR6502_INCREMENTAL_REWRITE_VALIDATION_IMPLEMENTATION_PLAN.md)
· [Previous results](../6502-incremental-callee-analysis/README.md)

## Decision

**Enable pointer proof reuse and immutable history sharing in Strict
and Estimated. Keep the established search (B) as the compiler default.**
Continue full validation of register copies. Neither comparison of
physical inputs saved a replay on the two development cases.

### Paired release times

Median seconds at `-O2` include process startup, compilation and the
XEX write. Each row uses one selection policy. Fresh, Pointer, Shared
and Both ran the same executable. Base predates these changes.

| Policy | Input | Base | Fresh | Pointer | Shared | Both | Both vs Fresh |
|---|---|---:|---:|---:|---:|---:|---:|
| Strict | TN | 1.811 | 1.813 | 1.786 | 1.805 | 1.779 | −1.87% |
| Estimated | TN | 1.771 | 1.776 | 1.747 | 1.756 | 1.739 | −2.11% |
| Strict | Full game | 2.936 | 2.964 | 2.939 | 2.908 | 2.926 | −1.27% |
| Estimated | Full game | 3.332 | 3.316 | 3.322 | 3.312 | 3.320 | +0.12% |

Pointer alone was faster than Fresh in all six TN rounds. Sharing
alone lowered the median on all four controls. Adding sharing to
Pointer saved another 0.40% on Strict TN and 0.46% on Estimated TN.
These small differences vary between runs. On the full game, Both
finished within 0.4% of Base under both policies. Treat the game's
elapsed time as effectively unchanged.

The [paired samples](samples.csv) and [medians and RSS](times.csv)
use the [repeat rule](../6502-whole-program-planning/timing.py). A
single serial run supplies several pairs. Compare the columns of the
same pair, since reversed rounds apply only to pairs that needed them.
Trace timings below include instrumentation and can overlap other
capture work. Use the untraced pairs to judge elapsed time.

### Standalone timing matrix

Median compile times in seconds compare Fresh with the two enabled
changes together. Negative percentages mean less time. All six TN
medians improved, with lower elapsed time in 17 of 18 paired rounds.
The game and practice results were mixed.

| Input | Goal | Strict Fresh | Strict Both | Change | Estimated Fresh | Estimated Both | Change |
|---|---|---:|---:|---:|---:|---:|---:|
| TN | `-O2` | 1.813 | 1.779 | −1.87% | 1.776 | 1.739 | −2.11% |
| TN | `-O3` | 1.782 | 1.752 | −1.70% | 1.786 | 1.744 | −2.33% |
| TN | `-Os` | 1.801 | 1.761 | −2.21% | 1.792 | 1.757 | −1.95% |
| Full game | `-O2` | 2.964 | 2.926 | −1.27% | 3.316 | 3.320 | +0.12% |
| Full game | `-O3` | 2.911 | 2.918 | +0.24% | 3.439 | 3.405 | −0.99% |
| Full game | `-Os` | 3.683 | 3.683 | +0.01% | 3.190 | 3.189 | −0.01% |
| Practice | `-O2` | 2.515 | 2.499 | −0.66% | 2.828 | 2.829 | +0.05% |
| Practice | `-O3` | 2.519 | 2.516 | −0.13% | 2.805 | 2.794 | −0.37% |
| Practice | `-Os` | 3.117 | 3.111 | −0.21% | 2.718 | 2.709 | −0.32% |

In addition to the usual repeat rule, we reversed the order on
matrix cases where Both took longer in all three initial rounds.
This added three rounds for the full game under Strict at `-Os`
and Estimated at `-O3`. Both sets of samples count toward the
medians. Neither slowdown persisted across both orders. In particular,
the Estimated `-O3` result changed direction in every reversed round.

## Work removed

On TN, each policy accepted one pointer-byte rewrite before placement
and one after rebinding. Each was checked four times. Reusing the
first successful check saved **six full replays and 846 routine
evaluations per compilation**. The first replay still builds summaries
from the frozen entering program. Each later check needs the same
decision and owner. Other decisions continue in their original order.

| TN per policy and goal | Fresh | Pointer reuse with shared history |
|---|---:|---:|
| Logical checks | 36 | 36 |
| Full preservation replays | 36 | 30 |
| Pointer summary builds | 8 | 2 |
| Routine evaluations at the pointer replay site | 1,128 | 282 |
| Deep copies of program snapshots in history | 29 | 13 |
| Peak live snapshots in history | 24 | 13 |

[Work totals](work.csv) distinguish the logical walk from actual
applications. The [per-check data](checks.csv) identify each caller,
history, decision position, outcome and reason for doing work. A hit
appears in the ordered history. It incurs no
`late_cleanup_preservation_replays` charge. The uninstrumented Base
has no per-check rows. A failed trial contributes work even when its
proposed records are discarded.

### Register copies

Both approaches to physical validation had **zero hits** on the
`-O2` controls. Even after restricting the check to the addresses and
byte classifications consumed by the validator, at least one answer
changed on every repeat. Full replay still succeeded. A moved operand
can invalidate a recorded input while preserving the choice of rewrite.

| Workload | Policy | First checks | Changed inputs | Largest map payload | Largest read log |
|---|---|---:|---:|---:|---:|
| TN | Each | 1 | 5 | 25,614 B | 41,024 B |
| Full Mr. Robot | Strict | 1 | 3 | 48,902 B | 81,984 B |
| Full Mr. Robot | Estimated | 2 | 5 | 48,954 B | 81,984 B |

The pilot charged about 69 ms in Strict and 97 ms in Estimated to
successful replays on changed maps in the full game. This exceeded
the variation in the earlier Estimated full-game [release samples](../6502-incremental-callee-analysis/samples.csv)
and justified testing narrower dependencies. The table uses the
subsequent study build. `record_bytes` estimates one proposed record,
including its fixed fields, map contents or allocated query buffer.
It excludes allocator and tree node overhead. Entries can share a map.
Summing these estimates would overstate live memory.

Across the four controls, total register-copy lookup time per compile
was 3–9 µs for exact maps and 169–639 µs for recorded reads. Capturing
the map and staging records took another 22–42 µs. The read log is
built during the replay itself, so its construction time is included
in `replay_us`. For that mode `capture_us` covers only final staging.

The [closed query interface](../../../src/mir6502/materialize/register_copies/observations.rs)
records negative answers and reads in other routines, including plans
the driver declined. Focused cases distinguish an unrelated move from
a new alias of a removed store. Keep both approaches experimental.
Numeric addresses participate directly in the current validator.

### Copies and allocation

The [allocation probe](allocations.csv) ran separately from timing.
Values below use decimal MB. Both combines immutable history sharing
and pointer reuse. Peak includes the entire compiler process's live
allocations as seen by the allocator.

| Standalone `-O2` | Fresh requests | Both requests | Fresh peak MB | Both peak MB |
|---|---:|---:|---:|---:|
| TN, either policy | 19,597,776 | 19,298,307 | 69.58 | 58.32 |
| Full game, Strict | 32,598,412 | 32,567,426 | 102.42 | 101.19 |
| Full game, Estimated | 35,297,568 | 35,235,019 | 125.04 | 108.42 |

On TN, pointer reuse alone saved 253,594 allocation requests.
Sharing alone saved 45,875. Together they reduced cumulative requested
bytes by 90.17 MB. The game has no retained pointer decision.
Its reductions came from sharing snapshots across consecutive edits.

## Standalone qualification

The [audit](validation_report.py) checked all 56 captures. Each
policy preserved its ordered choices, selected MIR, proof outcomes,
diagnostics, XEX, listing, map, relocation records, occupied end and
VM observations. The [images and cycle counts](qualification.csv)
also match the [previous release](../6502-incremental-callee-analysis/qualification.csv).
Every capture has one complete materialization, form pass, layout
solve and encoding, with zero sizing walks and zero selection fallbacks.
Binding trials and regional relinks stayed fixed.

Estimated passed all nine combinations of workload and goal. Strict
passed seven. The four-actor practice draw still took 550,187 cycles
at `-O2` and `-O3` against the 540,000 limit. An expected failure
must reproduce its observations and cycle counts.

The [Fixed test](../../../src/mir6502/selection/fixed/workload.rs)
compared typed proposals, individual checks, first failure and final
MIR from independent requests. Both policies ran TN at `$2C00` and
the full game at `$3000` with disabled, enabled and zero-budget
journals. Shadow runs recomputed the result and independently observed
physical reads. Their extra work is excluded from release measurements.

All five focused integration cases passed under the default policy.
Private Strict reproduced the same three failures on Base, Both and Reads.
Cleanup declined with `ObservableAlias`, the parameter-home case lacked
`parameter_home_trials` and `CheckRoom` used 75 bytes against an expected
73. Five X forwarding VM cases and the cross-call home VM case passed
under Strict. All local checks used standalone paths.

## Reproduction

Follow the [procedure build instructions](../6502-procedure-compilation/README.md#procedure-builds)
with the [same inputs](../6502-incremental-callee-analysis/inputs.csv)
and new capture directories. Use `ACTIONC_MIR6502_SELECTION=strict`
for S and `estimated` for E. Set `ACTIONC_MIR6502_ANALYSIS=incremental`
for both. Leave other procedure overrides unset. The [build identities](builds.csv)
use Base at `77f0330f` and one study executable per policy at
`efcb98d9`. Build the latter with `ACTIONC_MIR6502_VALIDATION=study`
and identify it under the Exact label. Only a study build reads
`ACTIONC_VALIDATION_RUN` at runtime.

| Label suffix | Study setting | History | Eligible proofs |
|---|---|---|---|
| Base | Unset | Original | None |
| Fresh | `fresh` | Owned | None |
| Pointer | `pointer` | Owned | Pointer |
| Shared | `shared` | Shared | None |
| Both | `pointer-shared` | Shared | Pointer |
| Exact | `exact` | Shared | Pointer and complete physical map |
| Reads | `reads` | Shared | Pointer and typed physical observations |

Run the [study driver](measure_validation.py) from the repository root
on macOS. Its arguments are the work directory, action and labels.
`capture` creates the two controls and `full` extends Fresh and Both
to nine cases each. Capture VM logs using the matching setting and
standalone full-frame, practice-frame and TN directory-panel tests.
Use `alloc` for the separate allocator measurements. For the timing
actions, keep other builds, traces and profilers idle.

With `WORK` pointing at the capture directory and `OLD` containing
the original procedure builds labelled Strict and Forecast, use the
following checks. Each timing run alternates order after warm-up,
checks every XEX and repeats noisy or slower pairs in reverse order.
Matrix runs reuse the two development cases already timed.

```sh
d=docs/benchmarks/6502-incremental-rewrite-validation
python3 -m unittest discover -s "$d"
python3 "$d/validation_report.py" "$WORK" audit --full
for p in S E
do
  python3 "$d/measure_validation.py" "$WORK" controls \
    "${p}Base" "${p}Fresh" "${p}Pointer" "${p}Shared" "${p}Both" "${p}Exact" "${p}Reads"
  python3 "$d/measure_validation.py" "$WORK" matrix "${p}Fresh" "${p}Both"
done
python3 "$d/validation_report.py" "$WORK" timings --full
ACTIONC_PROCEDURE_CAPTURES="$OLD" cargo test --release --locked --lib \
  standalone_validation_workloads -- --ignored --nocapture
```
