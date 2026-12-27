# MIR6502 selector-local measurement reuse

22 December 2026 · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_SELECTOR_LOCAL_MEASUREMENT_REUSE_IMPLEMENTATION_PLAN.md)
· [Design and experiment](../../MIR6502_EMISSION_MEASUREMENT_DESIGN.md)

Reusing measurements saved a median **391 ms on Mr. Robot** and **214 ms
on TN** in six paired release builds. The compiler chose the same programs
and produced identical XEX files across 28 builds. Both changes earned
their cost on this host.

## Work eliminated

The [production comparison](qualification.csv) covers 28 program/runtime pairs.
The first change reuses the cost of an unchanged batch and compares finalized
lengths. The second also shares placement between costs and physical views.

| Program | Control | Reuse costs | Share placement | Physical maps in each build |
|---|---:|---:|---:|---:|
| Mr. Robot practice, standalone $3000 | 101 / 808 | 83 / 664 | 51 / 408 | 48 |
| TN, cartridge $2C00 | 80 / 480 | 56 / 336 | 38 / 228 | 32 |
| ALLOCATE cart | 35 / 172 | 29 / 142 | 19 / 94 | 19 |
| CIRCLE.DM1 cart | 4 / 16 | 4 / 16 | 4 / 16 | 4 |
| All 28 builds | 1,110 / 6,060 | 945 / 5,100 | 691 / 3,652 | 665 |

Each pair shows actual whole-program emissions / inner layout probes. The
[study](../6502-emission-study/README.md) tracked logical requests and counted
hits separately. The observed counts match its predictions for both main
programs. No selector, placement trial or proof was skipped.

[PreEmission](../../../src/mir6502/pre_emission.rs) retains successful evidence
until its borrow ends. Verifying a program alone cannot populate a measurement.
The [emitter](../../../src/mir6502/emit.rs) finishes all patches, then retains
the payload length, converged layout, block ranges, machine ranges and execution
ranges. It drops the instruction buffer. It resolves every requested reference
set against that layout, including old accesses removed by a rewrite. Routine
costs are aggregated only on demand. A restored proposal starts fresh.

## Equivalence

All XEX files, listings, diagnostic streams and public compiler results matched.
For each compiler version, the [comparison](compare.py) also checked 520,903
semantic trace events across the 28 cases. It removes emission and request wrappers,
reattaches their descendants to the original parent, renumbers event and attempt
references and compares the contents of referenced MIR files by SHA-256. It
keeps selection, rejection, replay, ranges and final-artifact events. All work
counts except actual emission invocations and inner probes matched. Exact trace
IDs are local to a run.

The [library driver](selected.rs) compares its object with the CLI and captures
the debug representation of the complete compiled program, including code,
relocations, symbols, maps, proofs, expanded input and warnings. The CSV gives
SHA-256 identities for the XEX, listing, public result and normalized journal.
The control used the working tree at `3ee63ea6`. The measured Rust sources
included existing uncommitted changes. Hashes use the [study convention](../6502-emission-study/README.md#controls).

| Version | Commit | Rust source SHA-256 |
|---|---|---|
| base | `3ee63ea6` | `0c165480f6728b314fcd04b79b13dae3ada3cd3589ae44b00934875f66edf793` |
| one | `1cfd50b3` | `8fc7afc5553f13a49f2130d0a225a82a8f8d082912de2ca6584a746d325efb68` |
| two | `79c415c2` | `dc9fac8235e471a297f96e2cf4c0307729fb5858cb028d219aadd1ae76b8dcd9` |

As an independent check, we built a clean archive of `79c415c2` and compared
it with the study's clean `6fa4746d` control. The Rust sources of `6fa4746d`
and `3ee63ea6` are identical. XEX, listing, diagnostics and normalized trace
events matched for both programs. The clean build gave the same emission and
probe counts as the workspace. Its Robot image is 12,948 bytes, compared
with 13,024 in the workspace. TN is 9,427 bytes in both.

## Serial results

The [72 timed compiles](timing.csv) ran on an Apple M1 Pro with macOS 15.8.2,
rustc 1.99.0 and Python 3.15.3. We warmed each program and compiler once.
Each of six rounds used a different order of the three versions. Every compile
started a fresh release CLI process with tracing and listings disabled.
No tests or other builds ran concurrently. Each XEX matched its reference
after timing. CPU includes user and system time. RSS is each child's peak
resident memory.

| Program | Version | Median wall s | Range s | Median CPU s | Median / largest peak MiB |
|---|---|---:|---:|---:|---:|
| Mr. Robot | Control | 6.569 | 6.418–6.702 | 6.553 | 107.8 / 115.1 |
|  | Reuse costs | 6.465 | 6.302–6.594 | 6.432 | 110.3 / 122.5 |
|  | Share placement | 6.195 | 6.012–6.241 | 6.153 | 114.2 / 117.1 |
| TN | Control | 3.688 | 3.591–3.702 | 3.678 | 87.7 / 94.4 |
|  | Reuse costs | 3.573 | 3.484–3.609 | 3.564 | 88.5 / 92.2 |
|  | Share placement | 3.480 | 3.376–3.523 | 3.470 | 85.2 / 90.1 |
| CIRCLE.DM1 | Control | 0.132 | 0.127–0.133 | 0.130 | 21.0 / 22.2 |
|  | Reuse costs | 0.132 | 0.128–0.133 | 0.130 | 20.0 / 22.0 |
|  | Share placement | 0.132 | 0.127–0.133 | 0.130 | 20.1 / 21.6 |
| ALLOCATE | Control | 0.130 | 0.126–0.168 | 0.128 | 18.4 / 20.2 |
|  | Reuse costs | 0.129 | 0.125–0.133 | 0.127 | 18.3 / 19.4 |
|  | Share placement | 0.126 | 0.121–0.160 | 0.124 | 17.9 / 18.9 |

Each cell below gives median paired wall / CPU savings in milliseconds and
the number of rounds with a faster wall time. Differences are computed within
each round before taking the median.

| Change | Mr. Robot | TN | CIRCLE.DM1 | ALLOCATE |
|---|---:|---:|---:|---:|
| Control → Reuse costs | 110.8 / 117.0 · 6/6 | 114.1 / 115.4 · 6/6 | 0.3 / 0.4 · 3/6 | 2.0 / 1.9 · 5/6 |
| Reuse costs → Share placement | 291.3 / 291.2 · 6/6 | 93.1 / 97.6 · 5/6 | 0.2 / 0.3 · 3/6 | 3.0 / 3.0 · 4/6 |
| Control → Share placement | 391.3 / 401.3 · 6/6 | 214.1 / 213.9 · 6/6 | 0.2 / 0.2 · 4/6 | 5.1 / 5.0 · 4/6 |

Both increments reduced median compile time on both main programs.
The one slower TN comparison against cost reuse was round five, when
placement sharing took 36 ms more wall time and 17 ms less CPU time.
The total savings are close to the [prototype's 362 and 203 ms](../6502-emission-study/README.md#serial-results).
CIRCLE.DM1 had no repeated emissions and stayed within a millisecond
on paired medians. ALLOCATE saved about 5 ms, with wider variation
in individual wall times.

Mr. Robot's median peak RSS rose by 6.4 MiB in the first run. A
[separate memory check](robot-rss.csv) repeated the same CLI measurement
with just the control and final compiler. After warming both in round 7,
we ran the control first in even rounds and the final compiler first in odd
rounds, from 8 through 13. The medians were 110.4 and 108.7 MiB respectively.
Across all twelve pairs the medians were 109.6 and 110.7 MiB, and the largest
peaks were 115.1 and 119.2 MiB. The initial increase was inconsistent.
The measurements leave room for a small memory cost. Each selector retains
layout and ranges for its live candidates until their borrows end.

## Qualification

The MIR6502 suite passed 1,771 library tests and 207 integration tests.
These include XEX length checks against the writer for empty and linked
programs, both orders of cost and map requests, branch relaxation, deferred
storage movement, failed verification and fixups, and mixed-batch rollback.
The [phase trace test](../../../tests/mir6502_phase_trace.rs) compares
tracing off, complete and truncated traces, and per-routine reporting.
It checks both runtimes and counts two actual emissions per accepted
word-sharing batch in the fixture.

All 16 opt-in MADS checks passed, including relocation and reconstruction
from LF and CRLF listings. The [word-sharing corpus run](../../../src/mir6502/materialize/word_load_sharing_measurements.rs)
observed 12 active batches. Every batch used two emissions.

The [VM suite](../../../tools/vm-runtime-tests) passed 621 tests across
the library and 140 default-feature integration targets. These include the
Mr. Robot frame-cost test, TN dispatch and file copies, both runtimes, ABI,
read ordering and register preservation. The separate `tn-c-reference`
feature and 16 ignored VM checks were outside this run.

## Reproduction

Use an external output directory with subdirectories `base`, `one` and `two`.
From the checkout for each version, build the release library and both binaries
together. Keep the evidence scripts from the final checkout. The runners use
Python 3.10 or later and POSIX `wait4`. Set `out` to the absolute output
directory, `bench` to the absolute directory containing this file and
`version` to the version name.

```sh
set -eu
dest="$out/$version"
mkdir -p "$dest"
CARGO_TARGET_DIR="$dest/target" cargo build --locked --release --lib \
    --bin actionc --bin actionc-emit
release="$dest/target/release"
cp "$release/actionc" "$release/actionc-emit" "$dest/"
rustc --edition 2024 -O "$bench/selected.rs" -L "dependency=$release/deps" \
    --extern "actionc=$release/libactionc.rlib" -o "$dest/selected"
python3 -B "$bench/../6502-emission-study/run.py" "$dest/cases" "$dest" "$dest" \
    release:ref,release:trace --cases all
```

Run the following from the final source root with identical inputs for all
versions. Use a fresh directory for each trace bundle. Check the source
identities before comparing with the published workspace values.

```sh
python3 -B "$bench/compare.py" "$out" base one two --generate > "$out/qualification.csv"
python3 -B "$bench/time_cli.py" "$out" > "$out/timing.csv"
python3 -B "$bench/summarize.py" "$out/timing.csv"
```
