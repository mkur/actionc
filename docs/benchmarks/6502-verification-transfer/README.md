# MIR6502 verification transfer

22 December 2026 · [Design](../../MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_VERIFICATION_TRANSFER_IMPLEMENTATION_PLAN.md)
· [Previous release measurements](../6502-selector-reuse/README.md)

Reusing verification saved a median **485 ms on Mr. Robot** and **326 ms
on TN** in paired release compiles. Both improved in all six rounds with
identical output. The compiler still performs the same number of emissions,
layout probes and physical checks.

## Work eliminated

[`LateProgram`](../../../src/mir6502/pre_emission.rs) moves one successful
bound pre-emission check with the selected program and its origin. The next
selector can use that check, even when the previous selector accepted a
rewrite. Each selector still measures layout independently. Restoring even
one rejected routine consumes the proposal and creates a fresh unchecked
candidate. An intact baseline keeps its own check through rollback.

The [ordered calls](handoffs.csv) cover the complete compile, including
checks outside the selectors. Each column gives the outcome at the same
site in successive builds. Trial numbers restart at one per program.
The table counts actual bound pre-emission verifier calls.

| Last selector carrying verification | Commit | Mr. Robot standalone $3000 | TN cart $2C00 |
|---|---|---:|---:|
| Control | `456ce7f2` | 52 | 38 |
| Register copies | `410b4322` | 48 | 36 |
| Pointer promotion | `36fea0b2` | 40 | 32 |
| Pointer load sharing | `0160b2ea` | 40 | 28 |
| Word load sharing | `99a2a775` | 32 | 24 |
| Checked ranges | `d3a481dc` | 32 | 22 |

All five increments matched the projected call counts. In four Robot trials
the two pointer selectors between promotion and X forwarding requested no
measurement. Passing the owner through those selectors saved four checks.
TN used the last two handoffs from word sharing to checked ranges.

Across [28 builds](qualification.csv), bound pre-emission calls fell from
**693 to 367**. The 326 avoided checks all came from selector inputs.
Of 402 original input checks, 76 still required the verifier. All 141
proposal checks and 150 bound checks outside the selectors remained.
The other 412 checks kept their order, phase and binding state, including
176 checks before helper resolution.

## Equivalence

The [comparison](qualify.py) uses the [existing library driver](../6502-selector-reuse/selected.rs)
and [artifact checks](../6502-selector-reuse/compare.py). It additionally
requires the complete work counters and raw `events.jsonl` to match. This
covers all emission attempts and event links before normalization. The
release comparison includes XEX, listing, diagnostics, complete compiled
results with relocations and maps, and referenced MIR snapshots.

The [disposable instrumentation](instrument.py) records entry to
`verify_with_binding_phase`, including the phase, binding state and origin.
Within each selector the [collector](count.py) distinguishes the original
input from proposals. An inherited result is recorded once at the first
verification request on an already checked view. Repeated requests within
a view are local. Replacing inherited entries with calls must reconstruct
the control sequence exactly. A second run invokes the ordinary verifier
on every inherited result and fails on disagreement. Its extra checks are
excluded from the counts. All diagnostic images must match the release XEX.

The control, slice 2 and slice 5 matched on every build, including all
523,088 raw events per version. The `events` column counts the 520,903
events retained by the earlier comparison. The `raw_journal` column gives
the SHA-256 digest before filtering. The independent recheck confirmed
all 326 inherited results.

| Program | Emissions | Inner probes | Physical maps |
|---|---:|---:|---:|
| Mr. Robot standalone | 51 | 408 | 48 |
| TN cart | 38 | 228 | 32 |
| CIRCLE.DM1 cart | 4 | 16 | 4 |
| ALLOCATE cart | 19 | 94 | 19 |
| All 28 builds | 691 | 3,652 | 665 |

A separate release comparison of clean archives at `456ce7f2` and
`d3a481dc` matched both primaries on XEX, listing, diagnostics, trace
output, raw events and work counters. Each archive used an independent
Cargo target directory. Clean Mr. Robot produced 12,948 bytes, compared
with 13,024 in this workspace. TN produced 9,427 in both. Each comparison
used its own control.

The MIR6502 suite passed 1,776 library tests and 207 integration tests
across 38 targets. The [trace test](../../../tests/mir6502_phase_trace.rs)
covers disabled, complete and truncated traces, per-routine reporting
and the two-emission bound for an intact word-sharing batch. All 16
opt-in MADS checks passed, including relocation and reconstruction
from LF and CRLF listings. The diagnostic script produced identical
instrumented sources from both line endings.

The [VM suite](../../../tools/vm-runtime-tests) passed 621 tests across
the library and 140 default-feature integration targets. Coverage included
cart and standalone, ABI, retries, register preservation, TN and Mr. Robot.
The optional `tn-c-reference` feature, 16 ignored VM checks and 13 other
ignored backend checks were outside this run.

## Serial results

The [72 timed compiles](timing.csv) ran on an Apple M1 Pro with macOS
15.8.2, rustc 1.99.0 and Python 3.15.3. We warmed each program and compiler
once, then ran six serial rounds with all six possible compiler orders.
Each compile started a fresh release CLI with tracing and listings disabled.
No tests, probes or other builds ran concurrently. Each XEX was checked
after timing. CPU includes user and system time. RSS is each child's peak
resident memory.

| Program | Version | Median wall s | Range s | Median CPU s | Median / largest peak MiB |
|---|---|---:|---:|---:|---:|
| Mr. Robot | Control | 6.093 | 6.010–6.183 | 6.090 | 108.1 / 114.2 |
|  | Through promotion | 5.811 | 5.726–5.890 | 5.806 | 106.7 / 113.0 |
|  | Through ranges | 5.636 | 5.522–5.678 | 5.634 | 108.4 / 112.1 |
| TN | Control | 3.419 | 3.388–3.435 | 3.416 | 83.4 / 89.9 |
|  | Through promotion | 3.284 | 3.253–3.310 | 3.282 | 85.4 / 87.7 |
|  | Through ranges | 3.086 | 3.061–3.125 | 3.084 | 86.8 / 95.0 |
| CIRCLE.DM1 | Control | 0.128 | 0.127–0.132 | 0.127 | 18.5 / 20.4 |
|  | Through promotion | 0.129 | 0.128–0.132 | 0.127 | 18.3 / 20.0 |
|  | Through ranges | 0.129 | 0.128–0.134 | 0.127 | 18.7 / 21.6 |
| ALLOCATE | Control | 0.122 | 0.121–0.126 | 0.120 | 17.1 / 18.5 |
|  | Through promotion | 0.117 | 0.116–0.120 | 0.115 | 17.5 / 18.6 |
|  | Through ranges | 0.113 | 0.113–0.117 | 0.112 | 16.9 / 17.8 |

Each cell below shows the median paired savings in wall / CPU milliseconds
and how often wall time improved. We computed the difference within each
round before taking the median.

| Change | Mr. Robot | TN | CIRCLE.DM1 | ALLOCATE |
|---|---:|---:|---:|---:|
| Slices 1–2 | 291.4 / 291.5 · 6/6 | 132.9 / 133.1 · 6/6 | -0.5 / -0.5 · 2/6 | 5.0 / 5.0 · 6/6 |
| Slices 3–5 | 201.5 / 199.5 · 6/6 | 192.5 / 192.5 · 6/6 | -0.2 / -0.2 · 2/6 | 3.7 / 3.6 · 6/6 |
| All five slices | 484.8 / 484.5 · 6/6 | 325.6 / 325.4 · 6/6 | -1.1 / -1.1 · 1/6 | 8.3 / 8.3 · 6/6 |

Both groups of selectors contributed repeatable savings on the two main
programs. ALLOCATE eliminated 10 of 19 bound checks and improved in
all six rounds. CIRCLE.DM1 had four checks and no handoffs. Its paired
wall time rose by 1.1 ms. Mr. Robot's median peak RSS moved by 0.3 MiB
and TN's rose by 3.4 MiB.

For the [follow-up measurements](repeat.csv), the [runner](repeat.py)
warmed both versions in round 7 and alternated which ran first from round
8 onward. It kept the same fresh processes, options and XEX comparison.

* TN's eight extra pairs reversed the initial memory difference. Median
  peak RSS was 90.5 MiB for the control and 87.2 MiB for the final compiler.
  Across all 14 pairs the medians were 87.3 and 87.1 MiB and the largest
  peaks were 100.9 and 95.0 MiB. The initial rise was inconsistent. TN
  compiled faster in every pair.
* CIRCLE.DM1's 24 extra pairs showed a median paired slowdown of 0.19 ms.
  The direction changed with run order. Across all 30 pairs the median
  paired slowdown was 0.27 ms wall and 0.20 ms CPU on a 128 ms compile.
  A small cost remains possible on programs with no verification to reuse.

## Reproduction

The timing labels `base`, `one` and `two` denote the control, slice 2 and
slice 5 respectively. Measurements include pre-existing workspace edits.
The [source hashes](../6502-emission-study/README.md#controls) cover sorted
Rust paths under `src` and their SHA-256 digests.

| Label | Rust source SHA-256 |
|---|---|
| base | `dc9fac8235e471a297f96e2cf4c0307729fb5858cb028d219aadd1ae76b8dcd9` |
| one | `e68422897e84778e68bb81844dedfde361b5ade5b039a0c19d521aaca1710394` |
| two | `bc1506b36cd0192be915dec50b0028d18a6a66a1f9ec76a50d147ab2713ae967` |

Use Python 3.10 or later on a POSIX host. Set `out` to a fresh absolute
directory and `here` to the absolute directory containing these scripts.
For `base`, `one` and `two`, run the first shell block in the
[release build and capture instructions](../6502-selector-reuse/README.md#reproduction)
with `bench="$here/../6502-selector-reuse"`. Generate the public results from
the final checkout using the same sample inputs.

```sh
set -eu
bench="$here/../6502-selector-reuse"
python3 -B "$bench/compare.py" "$out" base one two --generate > "$out/outputs.csv"
```

Run the following from the source root of each of the six commits in the
table, setting `v` to `base`, `s1`, `one`, `s3`, `s4` and `two` in order.
Use a separate Cargo target directory for each checkout to prevent stale
artifacts when source timestamps predate the previous build.
All source instrumentation happens in the disposable directory.

```sh
set -eu
p="$out/probe-$v"
python3 -B "$here/instrument.py" src "$p"
CARGO_TARGET_DIR="$p/target" CARGO_PROFILE_DEV_DEBUG=0 \
    CARGO_PROFILE_DEV_OPT_LEVEL=1 cargo build --locked --manifest-path "$p/Cargo.toml" --bin actionc
cp "$p/target/debug/actionc" "$p/"
python3 -B "$here/count.py" "$p" "$out/base/cases" > "$out/$v-calls.csv"
case "$v" in
    base|two) python3 -B "$here/count.py" "$p" "$out/base/cases" --all > "$out/$v-all.csv" ;;
esac
```

Run the independent recheck and comparison in the final tree. Wait for
all testing and other builds to finish before timing.

```sh
set -eu
RECHECK_INHERITED=1 python3 -B "$here/count.py" "$out/probe-two" "$out/base/cases" \
    --all > "$out/recheck-all.csv"
python3 -B "$here/qualify.py" "$out" > "$out/qualification.csv"
python3 -B "$bench/time_cli.py" "$out" > "$out/timing.csv"
python3 -B "$bench/summarize.py" "$out/timing.csv"
python3 -B "$here/repeat.py" "$out" > "$out/repeat.csv"
```
