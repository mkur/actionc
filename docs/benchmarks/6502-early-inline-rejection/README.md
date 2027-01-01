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

## Candidate selection

The `candidate` column records eligibility for the new prediction.
The compiler still ran every reference trial. All decisions, binaries,
diagnostics and occupied ends matched the first audit at `35dd4f3a`.
The [additional inputs](probes.csv) vary 16 callback expressions in
each of the filter and repeated-map drivers. Each gets two layouts.
Run the collector with `--suite probes` to reproduce them. Run
`compare.py DIRECTORY` on either set to evaluate the following rules.

| Rule | Reference runs skipped | Wins lost | Additional runs skipped | Wins lost |
| --- | ---: | ---: | ---: | ---: |
| All positive automatic predictions | 34 | 3 | 56 | 4 |
| Captured local, value form | 3 | 0 | 36 | 2 |
| Captured local, Boolean form with all writes | 4 | 0 | 20 | 2 |
| Selected shapes, growth at least 3 | 5 | 0 | 12 | 0 |
| Selected shapes, growth at least 2 | 7 | 0 | 20 | 0 |

**Use the last rule.** Limit it to one automatic call passing a byte
loaded from a local into A and captured in another local. Require a
bound byte result, no linked estimate and a single operation between
the leaf's input load and result store. Keep the trial if the proposed
branch expansion falls back to a different form.

* For arithmetic, require a local store of the result. A caller testing
  `n AND 15` or `n XOR 3` directly saved eight cycles at equal size.
* For comparisons, require a nonzero immediate and a caller comparison
  of the result. Direct Boolean expansion must retain every result write.
  Both `n=0` and `n#0` saved a byte and 18 cycles in one layout despite
  predictions of three bytes of growth.

This rule is a heuristic. The evidence covers the measured inputs.
The seven additional estimates on the original 51 builds cost too little
to resolve in ten alternating CLI pairs with selection unchanged. Median
paired differences for filter, repeated map and pointer filter were 1.10,
0.60 and 0.32 ms in favor of the instrumented build. All three ranges
included zero. The [timing driver](measure.py) uses untraced release
binaries, two warm-ups and ten measured pairs.
