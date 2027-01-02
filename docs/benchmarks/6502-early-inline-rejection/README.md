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

Run from the repository root at `7431c2b3` to reproduce the reference
search with prediction tracing enabled. The full Mr. Robot case requires
the generated inputs listed in the [application manifest](../6502-standalone-release/cases.csv).
The collector reports a missing directory and skips that case when the
inputs are unavailable.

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

## Release qualification

The [comparison](comparison.csv) pairs the measurement build at
`7431c2b3` with `a34abfa3`. All 101 standalone `-Os` inputs produced
identical XEX bytes, diagnostics and occupied ends. All ten accepted
expansions survived. Every unchanged group retained its measured decision.

| Inputs | Builds | Inline candidate core runs | Total core runs | Final emissions |
| --- | ---: | ---: | ---: | ---: |
| Original audit | 51 | 45 → 38 | 209 → 202 | 89 |
| Extra callback expressions | 32 | 64 → 44 | 256 → 236 | 122 |
| Reserved cases | 18 | 12 → 12 | 41 → 41 | 21 |

Filter + Map, its wrapper and three maps each went from eight to six
core runs. The pointer filter went from four to three. This removes
all five initial targets and the two corresponding wrapper trials.
The [reserved cases](../6502-inlining-cost/holdout.csv) used the
standalone rows plus Kalscope and the compatibility benchmark. None
met the new conditions. These builds check that unrelated work stays
unchanged. The extra callback expressions provide most of the additional
coverage of the rule itself.

The [tests](../../../src/mir6502/materialize/inlining_trial_tests.rs)
compare the rule on and off, exercise the last available trial slot
and protect smaller images, faster ties and omitted output writes.
Fourteen focused unit tests, eleven integration tests and twenty
standalone VM tests passed. All 32 callback measurements retained
their size, cycle, capture and jump counts. Eight inputs compiled
identically at both `-O2` and `-O3`, including Mr. Robot practice and TN.

### Timing

The [two runs](timing.csv) compare release compilers at `207d6843` and
`a34abfa3` on an Apple M4 Pro with Rust 1.99.0. Other builds were active
during the first run. One Mr. Robot invocation took nearly 15 seconds,
so we repeated the entire set. Each run has two warm-ups and ten measured
pairs per input, reversing compiler order on each pair. The table shows
the repeat in milliseconds. Saved is the median of paired differences,
followed by their range and the number of faster pairs.

| Input | Before | After | Saved | Range | Faster pairs |
| --- | ---: | ---: | ---: | ---: | ---: |
| tn-standalone | 1210.61 | 1216.33 | -1.26 | [-38.18, 24.48] | 5 |
| robot-standalone | 3719.98 | 3682.77 | 21.32 | [-81.03, 68.71] | 6 |
| filter-Direct | 26.46 | 26.80 | -0.35 | [-1.81, 0.78] | 3 |
| steps | 51.11 | 51.13 | -0.13 | [-5.44, 1.82] | 4 |
| translate | 39.59 | 39.69 | -0.21 | [-1.03, 1.00] | 3 |
| reuse | 81.06 | 80.22 | -0.23 | [-7.93, 5.72] | 4 |
| filter | 83.09 | 70.23 | 12.45 | [10.23, 14.85] | 10 |
| one | 63.14 | 56.02 | 7.76 | [6.20, 8.87] | 10 |
| filter-Indirect | 31.38 | 27.33 | 4.32 | [3.53, 5.98] | 10 |
| filter-Wrapped | 84.68 | 72.33 | 12.18 | [11.33, 13.71] | 10 |

The four drivers that avoided trials were faster in all 40 repeat pairs
and 37 of the first 40 pairs. Mr. Robot practice and TN showed no clear
speedup. The median paired difference for Mr. Robot changed sign between
runs. TN was faster in five of ten repeat pairs.

Small differences on unaffected inputs deserve caution. In a further
[30 pairs per control](controls.csv), the median change against the
original compiler ranged from 0.01 ms faster to 0.54 ms slower. Reuse
had the largest slowdown, winning nine of 30 pairs. Against the build
that computes the prediction without skipping trials it won 14 of 30.
All four ranges included zero. All work counters matched the original
compiler for these controls and none ran a new size prediction. The
results support enabling the targeted rule. They leave open a small
compile-time cost on other programs.

### Repeating the comparison

Use the current scripts with separate release binary directories for
the reference and candidate. Run the collector once per suite and
compiler, keeping each output in a separate directory. For example,
after building both revisions into the indicated directories, run
these commands from the repository root.

```sh
study=docs/benchmarks/6502-early-inline-rejection
work=build/early-inline
for suite in audit probes holdout
do
  python3 "$study/collect.py" "$work/shadow" "$work/before-$suite" --suite "$suite"
  python3 "$study/collect.py" "$work/new" "$work/after-$suite" --suite "$suite"
  python3 "$study/compare.py" "$work/before-$suite" "$work/after-$suite"
done
python3 "$study/measure.py" "$work/base" "$work/new" "$work/timed"
```

Use `7431c2b3` for `shadow`, `207d6843` for `base` and `a34abfa3`
for `new`. The timing script uses Python's Unix resource accounting
for the separate CPU column. Supply `--cases` with the names in
[timing.csv](timing.csv) to reproduce a particular input order. For the
additional controls, use `--rounds 30 --cases steps translate reuse filter-Direct`
with each reference compiler (`base` and `shadow`) and a fresh output directory.
