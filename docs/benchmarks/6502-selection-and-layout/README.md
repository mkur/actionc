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
| TN | 9,182 | 3 | 24 | 144 | 222 | 1.548 / 1.568 | 105,312 / 131,216 |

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
  added record.
* `policy B C` keeps diagnostic equality and reports both outputs and
  changed decisions. It requires a `policy.json` beside each XEX supplied
  by the qualifying runtime and proof checks. Include `xex` (SHA-256),
  `behavior` and `abi` (comparable observations), `proofs_passed` (true),
  `cycles` and `occupied_end` (exclusive address). Missing evidence fails.
  This comparison consumes evidence and does not run the VM itself.
