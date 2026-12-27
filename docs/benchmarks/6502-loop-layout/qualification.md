# MIR6502 loop layout qualification

24 December 2026 · [Design](../../MIR6502_LOOP_LAYOUT_DESIGN.md)
· [Plan](../../archive/implementation-plans/mir6502/MIR6502_LOOP_LAYOUT_IMPLEMENTATION_PLAN.md)
· [30 paired images](images.csv) · [Linked executions](linked.csv)

**Enable loop layout in `Mir6502Config::optimized()` for both runtimes.**
The default configuration leaves it off. Disabling peepholes also disables
it. Of 38 candidates that reached pricing, 21 changed order in 10 images.
Of the 17 refusals, 13 were scalar loops with unknown counts, two
would add a page penalty outside the loop and two contained transfers
the cost model could not price. The other 20 images were byte-identical
to their controls. All 30 kept their XEX sizes. Every changed listing
assembled byte-for-byte with MADS at its original origin and at an
origin `$0200` higher, checked against a fresh compile at each address.

## Execution at $2000

These are local CPU cycles including taken branch page penalties. Calls
to fill helpers count the JSR and exclude the helper bodies. The
[VM runner](measure.rs) measured execution, checked the ordered writes
and added the page cost omitted by the pinned VM. [py65](check_cycles.py)
independently matched every total.

| Routine | Runtime | Bytes | Control | Selected | Saved |
|---|---|---:|---:|---:|---:|
| BSORT | Standalone | 72 | 2,047,911 | 1,919,387 | 128,524 (6.28%) |
| BSORT | Cartridge | 72 | 2,048,165 | 1,983,903 | 64,262 (3.14%) |
| SIEVE1028 | Standalone | 159 | 7,906,643 | 7,443,326 | 463,317 (5.86%) |
| SIEVE1028 | Cartridge | 159 | 7,907,303 | 7,443,986 | 463,317 (5.86%) |
| SIEVE1899 | Standalone | 177 | 13,992,736 | 13,749,666 | 243,070 (1.74%) |
| SIEVE1899 | Cartridge | 177 | 13,929,806 | 13,536,716 | 393,090 (2.82%) |

* BSORT entered 254 times and ran the body 64,516 times. Its cartridge
  branch at `$3013` returns to `$2FF8`, crossing a page. Standalone
  branches from `$306B` to `$3050`. These match the isolated trials.
* Both SIEVE1028 marking loops saved the predicted 438,750 cycles.
  The same group moved the final scan too. Its continuation branches
  at `$2F3C` standalone and `$2EE4` cartridge remain on page. That
  adds `3 × (8,190 − 1) = 24,567` cycles saved in each build.
* SIEVE1899 still tested all 18,990 entries, including the 11,790 empty
  ones. The standalone continuation from `$3020` to `$2FFE` crosses a
  page on all 150,020 marking trips. The cartridge branch at `$2FC8`
  stays on page. The outer scan retained its original order.
* The runner checked all 65,025 BSORT array writes, both marking streams
  (146,490 and 150,020 writes), every bitmap after each pass, counts,
  guards and stack balance. [Raw totals](linked.csv) include both the
  full VM timing and the local page-adjusted result.

**Fresh compilation at $20F2.** An incoming branch would incur a new
page penalty for cartridge SIEVE1028 and standalone SIEVE1899. Each
kept its original marking loop. Cartridge SIEVE1028 still saved 24,567
cycles in the scan. Standalone SIEVE1899 tied the control. The other
four procedure savings were unchanged. All twelve control and selected
totals matched py65 at this origin as well.

## Where the count heuristic applies

Three selected loops had exact counts. The other 18 passed the two-trip
payback rule and had indexed memory accesses in the body. The latter
condition comes from the qualification run. Without it, a scalar
repeated-subtraction loop in Mr. Robot's number display charged an extra
34 cycles over 64 ticks. The empty-room peak rose from 5,639 to 5,643.
Restricting the unknown-count rule to indexed memory loops leaves both
Mr. Robot binaries unchanged. It also excludes Lander's scalar digit
loop, which cost two cycles on startup and saved 434 over the following
119 updates in the wider trial.

There is still a cost for entering a loop that immediately exits.
In an isolated TN `SetWin` padding loop, writing 0, 1, 2, 6 or 18 bytes
took 16, 54, 92, 244 or 700 cycles on both runtimes. The control took
14, 54, 94, 254 or 734. The two-cycle empty-entry penalty and one-trip
tie agree with the cost model. Tested writes crossed a page and left
the guard bytes intact. An indexed access gives no trip-count guarantee.

| Additional workload | Cartridge cycles | Standalone cycles |
|---|---:|---:|
| TN Init | 2,158 → 2,135 | 2,158 → 2,135 |
| TN SwapWin | 1,020 unchanged | 874 unchanged |
| KALSCOPE InitGr8, local | 47,683 → 47,191 | 47,794 → 47,686 |
| Boing through first frame | 9,724,648 → 9,724,604 | 9,737,395 → 9,737,351 |
| Boing next 119 updates | 1,957,630 unchanged | 1,958,288 unchanged |
| Plasma BuildDLists | 43,969 → 43,957 | — |
| Bobs BuildRowOffsets | — | 12,433 → 12,051 |
| Bobs BuildShiftedBobs | — | 30,584 → 30,161 |
| Bobs BuildDisplayLists | — | 49,347 → 49,335 |

The [demo probes and TN Init](workloads.py) used py65 with matching
non-stack memory changes. KALSCOPE used `RAMTOP=$A000` and skipped the four external
calls in both images. TN panel and Boing frame timings used the VM.
The graphics checks compared the same 120-frame input sequence.
These are CPU measurements without Atari DMA or interrupt timing.

Standalone Mr. Robot practice matched all 320,576 state bytes per
scenario over 64 ticks. Empty-room play and draw took 293,753 cycles
combined with a peak of 5,639. The four-enemy run took 664,656 cycles
with a peak of 11,518. Both totals and peaks matched the control.

## Compiler work

The 30 builds went from 422 to 432 emission invocations and from 2,314
to 2,362 relaxation probes. All ten groups passed validation. No build
started more than one layout trial or repeated materialization, home
selection or product selection. Every accepted change passed a complete
comparison of the selected storage, addresses, payload and fixups.

| Program | Runtime | Emissions | Probes | Median wall seconds | Median CPU seconds |
|---|---|---:|---:|---:|---:|
| TN | Cartridge | 22 → 23 | 132 → 138 | 3.145 → 3.059 | 2.989 → 3.018 |
| TN | Standalone | 22 → 23 | 132 → 138 | 3.007 → 3.027 | 2.972 → 2.988 |
| Mr. Robot | Cartridge | 39 → 39 | 312 → 312 | 7.595 → 7.301 | 7.407 → 7.240 |
| Mr. Robot | Standalone | 39 → 39 | 312 → 312 | 7.616 → 7.658 | 7.460 → 7.502 |

One warm-up per compiler preceded four paired release runs, alternating
which compiler went first. Each CLI invocation wrote an XEX and listing
without tracing. Every XEX matched the corresponding matrix image.
The VM suite was active during timing. The small differences provide
a regression check with limited precision. Work counts come from
separate traced builds.

The [focused unit tests](../../../src/mir6502/loop_layout/tests.rs)
cover both orders, all 256 low origin bytes, conflicts, failed trials
and whole-image rollback. The [linked tests](../../../tests/mir6502_loop_layout.rs)
check the optimized default against explicit selection, page-sensitive
refusal and MADS relocation. The [VM tests](../../../tools/vm-runtime-tests/tests/loop_layout.rs)
compare empty, one-trip and longer loops at two origins in each runtime.
The matrix tools and listing checks were exercised on LF and CRLF text,
keeping the XEX and machine data byte-exact.

The scoped checks passed 2,768 library tests, 220 integration tests and
660 VM tests. Fourteen optional MADS checks and the TN panel and file
copy qualification at `$3000` passed separately. The TN qualification
covered both TN and TNDBG on both runtimes.

## Reproduction

The control used the working tree at `17539e64`, including pending call,
placement and runtime-contract changes. Its 30 hashes matched the
[constant scaling matrix](../6502-constant-scaling/images.csv). Both
sides used the same samples, pending changes, modern profile and release
settings. To isolate the selector on another checkout, build once with
`enable_loop_layout` set to false in `optimized()` and once with it true.
Keep the other options fixed. Save the two pairs of release binaries
in `$d/base/bin` and `$d/final/bin`. Use a fresh directory for the traces.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
```

[qualify.py](qualify.py) builds the matrix and checks the work counters,
sizes and selection outcomes. Omit `--build` to compare existing traces
and images. Run from the repository root with Python assertions enabled,
the VM dependencies and the same ROMs as the [audit](README.md#reproduction).

```sh
a=docs/benchmarks/6502-loop-layout
d=build/loop-qualification
python3 "$a/qualify.py" --build "$d/base" "$d/final"
python3 "$a/workloads.py" "$d/base" "$d/final"
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$d/target" -p actionc-vm
rustc --edition 2024 -O -L "dependency=$d/target/release/deps" \
    --extern "actionc_vm=$d/target/release/libactionc_vm.rlib" "$a/measure.rs" -o "$d/measure"
for side in base final; do
    python3 "$a/linked.py" "$d/$side" "$d/measure"
    python3 "$a/check_cycles.py" "$d/$side"
done
```

[linked.py](linked.py) reads procedure ranges from each build's own
listing. Repeat the two suite builds with `--origin 0x20F2` in a separate
directory for the second half of [linked.csv](linked.csv). The historical
assembly probes and pinned checksums are independent of this comparison.
