# Standalone MIR6502 selection and layout

[Implementation plan](../../MIR6502_SELECTION_AND_LAYOUT_IMPLEMENTATION_PLAN.md)
· [Reference comparisons](reference.csv) · [Raw timings](timing.csv)

## Independent controls

[A](A.json) and [A2](A2.json) are separate locked release builds of
`ab770cca` with clean compiler sources on the M4 Pro. The source manifest
SHA-256 was `d6211fbe5b0009e58defbcf78602d1818bf1f8b3668b1e3c3ef1186b7ab223e8`.
Its path and content pairs match the [earlier inputs](../6502-inline-profitability/inputs.csv).
The working directory changes the sort order of generated files.
Both builds reproduce [H](../6502-compiler-performance/controls.csv)
including the original decision digest. All work counters and the expanded
ordered selector records agree across the fresh pair.

| Standalone -O2 | XEX bytes | Builds | Emissions | Sizing probes | Decisions and supporting records | Median A / A2 (s) | Peak RSS A / A2 (KiB) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Mr. Robot full | 25,170 | 10 | 44 | 376 | 452 | 5.390 / 5.396 | 250,416 / 256,416 |
| TN | 9,182 | 3 | 24 | 144 | 225 | 1.548 / 1.568 | 105,312 / 131,216 |

The five emission columns in the CSV come from the parent of each
emission attempt. They count actual invocations. Timings use one warmup
per build then four serial alternating rounds with tracing off. Each timed
image must match its build's ordinary output. Memory is the maximum of
these four process samples.

## Reproduce from the repository root

Generate the [game inputs](../../../samples/mr-robot/README.md#build-and-test)
first. Use an empty work directory and a fresh label per build. Keep the
measurement scripts available when building the reference compiler.

```sh
unset MallocNanoZone ACTIONC_MIR6502_PEEPHOLES
export PYTHONDONTWRITEBYTECODE=1
p=docs/benchmarks/6502-compiler-performance
q=docs/benchmarks/6502-selection-and-layout
v=build/selection-layout
python3 "$p/run.py" "$v" prepare
for label in A A2
do
  mkdir "$v/$label"
  cargo build --locked --release --lib --bin actionc --bin actionc-emit --target-dir "$v/target-$label"
  cp "$v/target-$label/release/"{actionc,actionc-emit,libactionc.rlib} "$v/$label/"
  python3 "$p/run.py" "$v" identify "$label"
done
python3 "$q/compare.py" "$v" capture A A2
python3 "$q/compare.py" "$v" strict A A2
python3 "$q/compare.py" "$v" time A A2
python3 "$q/test_compare.py"
```

Append `--final` to capture and comparison commands in a fresh study to
include all nine standalone controls. The original strict driver remains
available. This study retains the full filtered journal, selector positions
(event and attempt IDs), semantic records, XEX, listing and both diagnostic
streams per build and case. The filter limits routine detail to r0.
The final selection resolves to the selected program identity. Goal timing
and cycle estimates remain part of the decision. Process times are separate.

[artifacts.rs](artifacts.rs) also verifies the library image against the CLI
and compares the complete derived debug record, including the private map,
relocations, proofs and proof attempts. This conservative comparison assumes
the same Rust debug format. A representation change needs review.

* `strict A A2` also checks H and requires equal work.
* `measurement A B` requires equal decisions and artifacts. The JSON report
  shows work deltas, the first divergent decision and all changes paired
  by kind, selector and occurrence. A missing side denotes an omitted or
  added record. The report also identifies the first differing ordered
  `plan-item` payload when a mechanism emits those records. The current
  emitter has no separate plan yet.
* `policy B C` keeps diagnostic equality and reports both outputs and
  changed decisions. It requires a `policy.json` beside each XEX supplied
  by the qualifying runtime and proof checks. Include `xex` (SHA-256),
  `behavior` and `abi` (comparable observations), `proofs_passed` (true),
  `cycles` and `occupied_end` (exclusive address). Missing evidence fails.
  This comparison consumes evidence and does not run the VM itself.

## Where the work went

[M](M.json) is the same driver with work-site tracing. Its compiler patch
is the `src` diff of the commit adding this section against `b080ecd8`.
The [comparison](measurement.json) shows only added counters. Every earlier
counter, decision and artifact matched A. Rebuild as M using the loop above
and run the following against the same inputs.

```sh
python3 "$q/compare.py" "$v" capture M
python3 "$q/compare.py" "$v" measurement A M
python3 "$q/work.py" "$v" M
```

[Work totals](work.csv) and [callers](callers.csv) include unsuccessful
proposals. Each case also retains an ordered `ledger.json` with event and
attempt IDs in the working directory. Callers include nested product and
placement scopes. A root entry belongs directly to output generation.

| Standalone -O2 | Mr. Robot full | TN |
|---|---:|---:|
| Core entries, each with a form pass | 10 | 3 |
| Routines entering lowering | 1,010 | 291 |
| Reused prefixes | 581 | 66 |
| Selector measurement requests | 82 | 52 |
| Already measured | 56 | 36 |
| Fresh selector emissions | 26 | 16 |
| Direct emissions for cleanup, inlining or finalization | 18 | 8 |
| Layout solves and corresponding encodings | 44 | 24 |
| Deferred storage iterations | 88 | 48 |
| Relaxation iterations | 364 | 144 |
| Sizing walks including additional branch probes | 376 | 144 |
| Basic blocks visited across sizing and encoding | 432,669 | 85,680 |
| Preservation, cleanup and relocation replays | 31 | 22 |

The game starts with the baseline, tries three inline groups, loop motion,
scalar captures and captured comparisons, then resumes for parameter homes,
cross-call homes and widened products. TN starts with the baseline, tries
captured comparisons and resumes for cross-call homes. Neither case needed
a fallback. The game also reuses five earlier winner costs. Both reuse
eight selected programs before requesting any new lowering for those inputs.
The current emitter still chooses instructions during its sizing and
encoding walks. These visits are counted separately from the form pass
inside core lowering.

## Observe one shared slot

Run the observer against complete M captures from the preceding section.

```sh
python3 "$q/budget.py" "$v" M
python3 "$q/test_budget.py"
```

[Counts by request type](budget.csv) and [ordered competing requests](proposals.csv)
describe the existing search. The first request for a complete alternative
takes the slot even if it fails. The observer never modifies the compiler.

| Standalone -O2 | First proposal | Current result | First denial | Later requests including that denial |
|---|---|---|---|---:|
| Mr. Robot full | Inline r29 into r30 at four sites | Applied, 60 bytes growth | Inline r29 into r34 | 32 |
| TN | Captured comparisons | Kept r15, r51 and r52, restored r57 | Register copies | 17 |

A denial can change the next proposal's input. Even the current result of
a nested trial is provisional until its parent accepts it. The observer
conservatively flags all decision records after the first denial in each
case's `budget.json`. The CSV's `after_denial` flag is evaluated when the
request starts. Its `observed` column always comes from the current run.
Some denied requests are inside parents that would themselves be denied.
The counts cannot predict the eventual winner, work saved or output size.

### Reading the observer

The reference core is mandatory. The observer follows selectors in journal
order and separates the request from work inside it.

* Reused winners, retained costs and proof checks using existing evidence
  are local. A fixed-program layout request can also reuse an existing
  measurement. The work ledger distinguishes those hits from new solves.
* The inline evaluator still needs patched bytes. A finalization consumes
  bytes for its enclosing proposal or reference. These consumers share
  the charge for the program that requested them.
* Inline trials, pre-home family trials and restorations, aggregate
  proposals, placement batches, products and grouped final layout edits
  compete. Entering an outer selector to evaluate its control leaves the
  slot open. A nested request cannot create a fresh slot.
* For the reviewed late selectors, the first measurement is the immutable
  original. Its successful measurement stays with that owner until the
  end of the attempt. A later fresh measurement therefore identifies a
  separate proposal or restored subset. Re-reading either owner's evidence
  adds no proposal. Cleanup marks the proposed program explicitly before
  asking for another complete layout. The observer rejects unfamiliar
  selector paths. Revisit these rules when ownership or request order changes.

For both `-O2` controls the ordinary compiler and the filtered trace
produced identical XEX bytes. With a zero-byte journal both also matched
the filtered run's XEX, diagnostics and complete work counters. Focused tests cover failed verification before layout, immutable
owner reuse, nested requests, rejection, and layout-only competition.

## First standalone instruction inventory

[forward.act](forward.act) isolates the direct byte argument case. Keep
parameter-home selection and late cleanup off to inspect the input to
forwarding. The three global bytes have fixed addresses. The caller has
one inline parameter byte. There is no embedded runtime or machine block.

| Routine | Ordinary forms at this boundary |
|---|---|
| Observe | Store A and X to fixed addresses, return |
| Forward | Save A to the parameter home, load zero into A, reload X from that home, tail jump to Observe |
| Main | Load A from the fixed input, tail jump to Forward |

Forwarding keeps the ABI store and inserts TAX before loading zero. The
body shrinks from 11 bytes to 9. A later placement can change the home
and the saving. [Selection records](../../../src/mir6502/emit/plan/mod.rs)
use MIR IDs and operation indices. The optional path declines uncovered
forms. Labels and source names are rendered only at the writer boundary.
