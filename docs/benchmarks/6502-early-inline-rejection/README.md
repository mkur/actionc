# Earlier rejection of MIR6502 size inlining trials

Modern standalone `-Os` · [Implementation plan](../../MIR6502_EARLY_INLINE_REJECTION_IMPLEMENTATION_PLAN.md)
· [Callback frame measurements](../../Action_2027/KNOWN_CALLBACK_FRAME_RESULTS.md#compiler-cost)

## Reference search

The [51 reference builds](images.csv) used the search at `207d6843` with
extra trace detail. The [group decisions](groups.csv) include separate
rows for each aggregate layout. Of 51 decisions, 45 reached layout, three
exceeded the existing estimated growth budget and three explicit requests
failed eligibility checks. Four expansions won. Fifteen builds ran no
inline candidate materialization, including TN.

| Group | Layouts | MIR estimate | Measured change | Outcome |
| --- | ---: | ---: | ---: | --- |
| Filter + Map, Keep | 2 | +3 | +3, +1 | Larger occupied extent |
| Wrapped Filter + Map, Keep | 2 | +3 | +3, +1 | Larger occupied extent |
| Pointer filter, Keep | 1 | +3 | +11 | Timing unavailable |
| Three maps, Increment | 2 | +2 | +3, +3 | Larger occupied extent |
| Direct filter, Keep | 1 | +3 | −5 | Applied |
| Mr. Robot, Jump to Ladder, full and practice | 1 each | +8 | −1 each | Applied |

A rule that declined all positive predictions would discard three
winners. The direct filter can omit one public result write. The
composed filter must preserve both. Mr. Robot has a linked estimate
of 22 bytes for both Jump and Walk. Jump saves one byte while Walk
grows by nine.

## Reproduction

Run from the repository root. Supply the directory containing the two
release binaries built with this study's trace fields and a destination
directory. Use a compiler from the measurement slice for the reference.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-early-inline-rejection/collect.py target/release build/early-inline/reference
```

The [collector](collect.py) builds the same substitutions as the
[standalone callback comparisons](../../../tools/vm-runtime-tests/tests/support/option_result_cost.rs),
the [small inlining cases](../6502-inlining-cost/cases.csv) and three
[application configurations](../6502-standalone-release/cases.csv).
It compares the traced load image with ordinary CLI output, checks for a
complete journal and reconciles candidate and total core runs against
the work counters. Only detailed routine snapshots are filtered to r0.
The layout, attempt ordinal and group ordinal identify each decision.
Empty costs were unavailable. The extent column is the signed change
in exclusive occupied end. The image table reports the final absolute
end. The last column of each group counts core runs within that trial.
