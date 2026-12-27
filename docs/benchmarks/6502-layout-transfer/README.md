# MIR6502 layout transfer

23 December 2026 · [Design](../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_LAYOUT_TRANSFER_IMPLEMENTATION_PLAN.md)
· [Verification-only baseline](../6502-verification-transfer/README.md)

Layout transfer removed **326 of 691 emissions** across 28 builds. The
final compiler beat the verification-only control in all six rounds on
both primary programs. Median paired savings were **189 ms on Mr. Robot**
and **69 ms on TN**. Every selected image was byte-identical.

The [follow-up compile-time audit](../6502-post-layout/README.md) separates
the remaining emission cost from verification, analysis and placement trials.

## Work eliminated

A successful measurement stays with the exact selected program at its
fixed origin. [`LateProgram`](../../../src/mir6502/pre_emission.rs) owns
the verification flag and the layout cell together. The [emitter](../../../src/mir6502/emit.rs)
borrows the finalized placement for the next cost or map query. It resolves
the requested references again, including accesses a rewrite removed.
Rejection keeps the original placement. Restoring even one routine discards
the trial's placement before changing the MIR.

The [release comparison](qualification.csv) covers 28 program/runtime pairs.
Each pair of numbers below gives whole-program emissions / inner layout
probes. The ownership refactor alone matched the control on every case.
All versions built the same number of physical maps and ran the same
bound pre-emission verifier calls.

| Optimized build | Control and slice 1 | With transfer | Maps | Verifier calls |
|---|---:|---:|---:|---:|
| Mr. Robot practice, standalone $3000 | 51 / 408 | 31 / 248 | 48 | 32 |
| TN, cartridge $2C00 | 38 / 228 | 22 / 132 | 32 | 22 |
| ALLOCATE cart | 19 / 94 | 9 / 44 | 19 | 9 |
| CIRCLE.DM1 cart | 4 / 16 | 4 / 16 | 4 | 4 |
| All 28 builds | 691 / 3,652 | 365 / 1,996 | 665 | 367 |

The [326 handoffs](handoffs.csv) saved 1,656 layout probes. Each row
identifies the first baseline use in the receiving selector, its placement
trial and the corresponding emission in the control. Trials and emissions
are numbered from one within each compile. Another 254 requests reused a
measurement within the same view in both builds.

Mr. Robot inherited five measurements per trial. X forwarding could reuse
the winner even after two intervening pointer selectors made no requests.
TN inherited eight per trial. In each trial word sharing replayed against
the old accesses and checked ranges then asked about the new program's own
accesses. Both used the winner's placement.

## Equivalence

The [instrumentation](instrument.py) records actual verifier calls,
emissions, probes and inventory builds in disposable compilers. It marks
each request as a miss, the first inherited use or a later local hit.
For each inherited request the [comparison](qualify.py) requires exactly
one corresponding successful emission and its probes in the control.
Every remaining diagnostic event must agree in order, including verifier
phase, binding state, origin and the sequence of physical and cost queries.

A second run independently re-emitted all 326 inherited placements through
fresh inputs with tracing disabled. The typed comparisons covered the
complete object layout, finalized length, block ranges, machine ranges
and execution intervals. All matched. It also recomputed 322 physical
maps, checked the protected versions of 182 of them and compared 123 cost
queries including per-routine sizes and home counts. These extra calls
are excluded from the work totals.

The [artifact checks](../6502-selector-reuse/compare.py) matched XEX,
listings, diagnostics, complete compiled results, symbols, relocations,
maps and MIR snapshots. Both the control and slice 1 produced identical
journals with 523,088 events. Slice 2 produced 522,436 events. Removing
only the start and end of the identified emissions from the control
and translating the remaining IDs preserved every request, parent link,
decision, rollback witness and final proof. The CSV's `events` column uses
the earlier normalization that removes all emission and request wrappers.
The two journal hashes cover the raw files.

With per-routine reporting enabled, the only change was the work statistic
`word-load-sharing-additional-emissions`. Each of 18 reported batches
charged one emission instead of two. An [isolated selector](../../../src/mir6502/materialize/word_load_sharing_tests.rs)
still charges two for an intact proposal with a fresh baseline. A mixed
proposal can require another emission. Failed attempts still count against
the seven-emission budget.

A separate comparison of clean archives at `e205bc1b` and `aefc95f8`
matched both primaries on XEX, listing, diagnostics, trace output and
linked events after the same deletions. The counts matched the table above.
Clean Mr. Robot produced 12,948 bytes, compared with 13,024 bytes in the
workspace. TN produced 9,427 bytes in both. Each used its own control.

The MIR6502 suite passed 1,777 library tests and 207 integration tests in
38 targets. The [trace fixture](../../../tests/mir6502_phase_trace.rs)
covered both runtimes, trace collection off, complete and truncated,
and per-routine reporting. All 16 opt-in MADS checks passed, including
relocation and reconstruction from LF and CRLF listings. The diagnostic
script produced identical instrumented source from LF and CRLF copies of
all 15 files it touches in both versions, in clean and workspace trees.

The separate [word-sharing corpus](../../../src/mir6502/materialize/word_load_sharing_measurements.rs)
passed on 28 cases. Each of the 12 active batches used one emission,
including both TN runtimes and the alternate origin $41C7.

The [VM suite](../../../tools/vm-runtime-tests) passed 621 tests across
the library and 140 default-feature integration targets. Two parallel
[argument snapshot tests](../../../tools/vm-runtime-tests/tests/call_predicates.rs)
shared a temporary filename. One read an empty source while the other was
writing it. Each case now has its own filename. All four tests in that
target passed together on rerun, including cart, standalone, LF and CRLF.
The optional `tn-c-reference` feature, 16 ignored VM checks and 12 other
ignored backend checks were outside this run.

## Serial results

The [72 timed compiles](timing.csv) used fresh release CLI processes
without tracing, listings or diagnostic probes. We warmed each program
and version once and used all six version orders in six serial rounds.
No tests or other builds ran concurrently. Every timed XEX matched its
reference. CPU includes user and system time. RSS is each child's peak
resident memory.

| Program | Version | Median wall s | Range s | Median CPU s | Median / largest peak MiB |
|---|---|---:|---:|---:|---:|
| Mr. Robot | Control | 5.751 | 5.717–5.789 | 5.718 | 108.2 / 122.0 |
|  | Owned facts | 5.713 | 5.705–5.765 | 5.695 | 104.9 / 117.5 |
|  | Transfer | 5.567 | 5.544–5.623 | 5.539 | 107.7 / 112.5 |
| TN | Control | 3.196 | 3.168–3.225 | 3.179 | 88.4 / 95.8 |
|  | Owned facts | 3.201 | 3.181–3.225 | 3.180 | 87.4 / 91.0 |
|  | Transfer | 3.116 | 3.087–3.196 | 3.089 | 89.7 / 96.3 |
| CIRCLE.DM1 | Control | 0.133 | 0.132–0.135 | 0.131 | 21.1 / 22.0 |
|  | Owned facts | 0.133 | 0.133–0.134 | 0.131 | 21.6 / 22.5 |
|  | Transfer | 0.134 | 0.134–0.135 | 0.132 | 21.1 / 22.2 |
| ALLOCATE | Control | 0.118 | 0.116–0.118 | 0.116 | 18.4 / 19.3 |
|  | Owned facts | 0.118 | 0.118–0.119 | 0.116 | 18.3 / 18.6 |
|  | Transfer | 0.114 | 0.113–0.115 | 0.112 | 18.5 / 18.9 |

Each cell below shows the median paired savings in wall / CPU milliseconds
and how often wall time improved. We computed the difference within each
round before taking the median.

| Change | Mr. Robot | TN | CIRCLE.DM1 | ALLOCATE |
|---|---:|---:|---:|---:|
| Control → owned facts | 22.1 / 23.7 · 5/6 | -13.7 / -4.7 · 3/6 | 0.1 / 0.2 · 3/6 | -0.0 / -0.0 · 3/6 |
| Owned facts → transfer | 152.3 / 156.1 · 6/6 | 85.3 / 85.2 · 5/6 | -0.7 / -0.6 · 0/6 | 4.0 / 3.9 · 6/6 |
| Control → transfer | 189.2 / 173.8 · 6/6 | 68.8 / 81.4 · 6/6 | -0.8 / -0.8 · 2/6 | 3.6 / 3.6 · 6/6 |

The transfer step accounted for most of the time savings. The refactor
alone had a smaller effect on Mr. Robot and mixed results on TN. The
compiler eliminated about 40% of emissions on both programs. The overall
time savings were about 3% and 2% respectively. Each compile still pays
for physical maps, discovery, replay, placement trials and final output.
ALLOCATE improved in every round. CIRCLE.DM1 had no layout to inherit.

The [follow-up](repeat.csv) used the [same two-version protocol](../6502-verification-transfer/repeat.py)
as the verification study. We warmed both versions in round 7, then
alternated which ran first.

* TN's initial median peak RSS rose by 1.3 MiB. In eight more pairs
  the medians were 88.5 MiB for the control and 87.7 MiB with transfer.
  Across all 14 pairs the medians were 88.4 and 89.3 MiB and the largest
  peaks were 95.8 and 96.3 MiB. The paired median increase was 2.2 MiB.
  A modest memory cost remains possible because the winning layout now
  survives between selectors. TN compiled faster in all 14 pairs.
* CIRCLE.DM1 requested one register-copy measurement in each of two
  trials. Neither placement had a second consumer. Across 24 more pairs
  the paired median slowdown was 0.69 ms. The direction varied with run
  order. Across all 30 pairs the paired median cost was 0.69 ms wall and
  0.51 ms CPU, about 0.5% of the compile. All four emissions and 16 probes
  remained unchanged.

## Reproduction

The measurements include pre-existing workspace edits on an Apple M1 Pro
running macOS 15.8.2, rustc 1.99.0 and Python 3.15.3. The [source hash](../6502-emission-study/README.md#controls)
covers sorted Rust paths under `src` and their SHA-256 digests.

| Label | Commit | Rust source SHA-256 |
|---|---|---|
| base | `e205bc1b` | `bc1506b36cd0192be915dec50b0028d18a6a66a1f9ec76a50d147ab2713ae967` |
| one | `1df00e22` | `00f0e5daf2d10b34790970f8e360aca30f23145def32e7566f4921186b62f050` |
| two | `aefc95f8` | `a1ccaafb6d091d96c4c3e02a25dfaf345caf2144aaab0ddf44f853f6f1b1107f` |

Use Python 3.10 or later on a POSIX host. Set `here` to the absolute
directory containing these scripts and `out` to a fresh absolute output
directory. Set `bench="$here/../6502-selector-reuse"`. Build each version
in a separate target directory from its source root using the first shell
block in the [release capture instructions](../6502-selector-reuse/README.md#reproduction).
Keep the same inputs for all versions.

Run the following from the source roots of the control and final compiler,
setting `v` to `base` and `two` respectively. The [collector](record.py)
checks each image against the uninstrumented control.

```sh
set -eu
p="$out/probe-$v"
python3 -B "$here/instrument.py" src "$p"
CARGO_TARGET_DIR="$p/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_OPT_LEVEL=1 \
    CARGO_INCREMENTAL=0 cargo build --locked --manifest-path "$p/Cargo.toml" --bin actionc
cp "$p/target/debug/actionc" "$p/"
python3 -B "$here/record.py" "$p" "$out/base/cases"
python3 -B "$here/record.py" "$out/$v" "$out/base/cases" --report
```

From the final checkout, recheck every inherited measurement and generate
the complete library results. Finish all other builds before timing.

```sh
set -eu
RECHECK_LAYOUT=1 python3 -B "$here/record.py" "$out/probe-two" "$out/base/cases"
python3 -B "$bench/compare.py" "$out" base one two --generate > "$out/outputs.csv"
python3 -B "$here/qualify.py" "$out" > "$out/qualification.csv"
python3 -B "$bench/time_cli.py" "$out" > "$out/timing.csv"
python3 -B "$bench/summarize.py" "$out/timing.csv"
python3 -B "$here/../6502-verification-transfer/repeat.py" "$out" > "$out/repeat.csv"
```
