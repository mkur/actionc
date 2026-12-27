# Keeping the destination byte index in Y on the 6502

The initial qualification below covers `-Os`. The [follow-up comparison](#balanced-and-speed-builds)
covers the same rewrite under `-O2` and `-O3`.

**Ten smaller XEXs, 128 bytes saved across 62 builds.** The other 52
match their controls byte for byte. The compiler changes one store in
each of five programs on each runtime. Two of those programs include the
same QR_1D benchmark. All ten savings match the [linked projections](../trials.csv).

[Design](../../../MIR6502_INDIRECT_BYTE_STORES_DESIGN.md) ·
[Implementation plan](../../../MIR6502_INDIRECT_BYTE_STORES_IMPLEMENTATION_PLAN.md) ·
[Reproduce](REPRODUCE.md) · [Sizes and hashes](production.csv)

The control is `b53f8856` and the implementation is `d95bd0c7`. Both
use the corrected TN copy bounds. The [historical audit](../README.md)
predates that fix. The comparison uses the [count rows](../tn.csv)
for TN and TNDBG and the original [control hashes](../images.csv)
elsewhere. The initial comparison uses `-Os` on MIR6502.

| Program | Cartridge bytes | Standalone bytes | Saved per XEX | Cycles saved per store |
|---|---:|---:|---:|---:|
| REAL | 1,535 → 1,523 | 1,809 → 1,797 | 12 | 16 |
| Bench with QR_1D | 4,942 → 4,929 | 5,653 → 5,640 | 13 | 18 |
| Full suite with QR_1D | 6,746 → 6,733 | 7,457 → 7,444 | 13 | 18 |
| TN | 8,845 → 8,832 | 8,859 → 8,846 | 13 | 18 |
| TNDBG | 11,487 → 11,474 | 11,501 → 11,488 | 13 | 18 |

## What changed

The [store rewrite](../../../../src/mir6502/late_cleanup/indirect_stores.rs)
keeps the original base capture and lets `STA (zp),Y` add the unsigned
byte index. In REAL, `TAY` saves the index already in A. The existing
outline survives. For indexed copies, Y holds the destination index and
X holds the separately loaded source index. TN's two increments wrap
in X before the table access. The two loads stay distinct even when
both use the same zero-page byte.

[Pointer evidence](../../../../src/mir6502/lower/indexed_bases/stores.rs)
belongs to a specific store. The global walk follows full definitions
and backedges. The table proof checks the selected arrays, relocation
targets, lookup bounds and initialization paths. It accepts a guarded
first-use initializer only when a private zero-initialized byte cannot
change before a complete binding. An address split into bytes for
printing can pass the numeric observation check. An escaping pointer
blocks the proof.

TNDBG also uses `$AA/$AB` for the last two incoming argument bytes of
a separate 12-byte call. The [caller check](../../../../src/mir6502/late_cleanup/caller_captures.rs)
requires a verified capture, a closed set of direct calls and a fresh
definition of each overlapping byte on every path to each call.
Omitted arguments and alternate entries block this exception. Explicit
scratch reads, live outputs and entry flag obligations still apply.
The [integration tests](../../../../tests/mir6502_indirect_byte_stores.rs)
exercise both runtimes.

## Execution and layout

* [27,648 paired executions](cpu.csv) compare the exact linked windows
  at both origins, over all 256 byte values, three destination alignments
  and, for copies, with and without a mutation between index reads.
  The [VM test](../../../../tools/vm-runtime-tests/tests/indirect_byte_stores.rs)
  covers signed steps from −3 to +3, distinct indices and overlapping data.
  The [linked checks](linked.py) also exercise REAL with controlled FASC
  output and check all 175 QR_1D bytes and untouched screen gaps.
* The [eight-character TN path](path.csv) falls from **1,316 to 1,172
  cycles** in all four builds. Both panels and depths 1–4 pass for lengths
  0–8 with and without an extension. The next slot, final guard and
  original filename passed to CIO remain intact.
* [Native workloads](workloads.csv) and [shifted workloads](shifted.csv)
  agree on cycles and peak stack. TN gains 13 bytes of arena space and
  the panel test still peaks at 10 stack bytes. Against the corrected
  controls, initialization changes by −67 to +104 cycles in about
  702,000. File copy changes by −28 to +12 cycles. SwapWin is unchanged.
* All 62 listings assemble identically with LF and CRLF, both natively
  and at `+$0200`. The [independent projection](verify.py) checks fixups,
  entry addresses and maps. Eight changed builds match their direct
  hand-linked trials. The other two retain the projected sizes and
  also rotate a later loop, SIEVE1028 on cartridge and SIEVE1899 on
  standalone. Reordering those control blocks and relocating their
  branches accounts for every remaining byte.
* [Static page crossings](pages.csv) count relative branches whose
  taken paths cross a page. For example, the full cartridge build
  rises from 18 to 28 such sites. This count cannot predict a workload
  without branch frequencies. The [sieve checks](sieve.csv) run the
  affected loops with a stride of 17. Rotation costs three extra cycles
  at zero iterations, breaks even at one and saves 315 at 106 iterations.
  All tested paths preserve the marks, registers, flags and stack pointer.

## Compiler work

The [trace counts](work.csv) include discovery, replay and repeated
selection under alternative placements. The 72 matches and 5 scalar
plus 24 indexed edits in accepted trials produce **two scalar and eight
indexed stores** in the selected images. There were no recorded
store-proof refusals for matched windows in this matrix. Unsupported
shapes such as Plasma's indirect source never enter that count.

| Work across 62 builds | Control | With indexed stores |
|---|---:|---:|
| Materializations | 163 | 163 |
| Parameter placement trials | 77 | 77 |
| Cross-call placement trials | 54 | 54 |
| Outline / loop layout / branch sharing trials | 27 / 16 / 25 | 27 / 16 / 25 |
| Emission invocations | 850 | 860 |
| Internal probes | 4,202 | 4,242 |
| Rewrite analysis builds | 437,995 | 438,237 |

REAL accounts for all ten additional emissions and 40 internal probes.
The store alone now triggers the existing whole-image size comparison
in three cartridge and two standalone trials. TN and TNDBG remain at
25 emissions and 150 probes per image. No per-store emission or
placement search was added.

[Alternating builds](compile.csv) show a compile-time cost on all ten
changed images. The table gives median seconds for three untraced
release invocations per compiler on the same machine. Each timed build
reproduced its expected XEX. These short runs describe this host.

| Program | Cartridge seconds | Standalone seconds |
|---|---:|---:|
| REAL | 0.215 → 0.300 | 0.201 → 0.273 |
| Bench | 2.015 → 2.071 | 2.263 → 2.376 |
| Full suite | 2.649 → 2.789 | 3.018 → 3.178 |
| TN | 3.549 → 3.803 | 3.500 → 3.738 |
| TNDBG | 5.316 → 5.747 | 5.301 → 5.646 |

The largest proportional increase was REAL, up 85 ms on cartridge
and 72 ms standalone. TN took about 7% longer on both runtimes with
unchanged emission counts. The measurements do not separate the cost
of individual analyses.

## Scope of qualification

For the initial size-only implementation, the [goal comparison](compare.py)
found byte-identical default, `-O2`
and `-O3` outputs for all 62 cases against their respective controls.
The [API checks](gates.rs) matched complete outputs with peepholes
disabled on the straight-line stores. In that configuration both
compilers reject the two WHILE fixtures with the same virtual-temp
diagnostics. With peepholes enabled all four fixtures build identically
with tracing off, full, filtered or truncated within each compiler.

The [backend checks](REPRODUCE.md#backend-and-timings) passed 2,043
MIR6502 library tests, 833 code generation tests, 9 artifact tests,
232 standard integrations, 20 opt-in MADS checks and 679 VM tests.
The separate TN directory, panel and copy workload passed for size
and balanced builds, with and without debugging, on both runtimes.

## Balanced and speed builds

Enabling the [store rewrite](../../../MIR6502_INDIRECT_BYTE_STORES_DESIGN.md)
under `-O2` and `-O3` saved **76 bytes across six images per goal** against
`eb54a757`. Each goal retained 56 byte-identical images. All 62 `-Os`
images still match [the original release hashes](production.csv).

| Program | Cartridge bytes | Standalone bytes |
|---|---:|---:|
| REAL | 1,544 → 1,532 | 1,818 → 1,806 |
| Bench with QR_1D | 4,994 → 4,981 | 5,705 → 5,692 |
| Full suite with QR_1D | 6,801 → 6,788 | 7,512 → 7,499 |

Both goals produced the same bytes for these six cases. TN and TNDBG
still need the separate size-only pass that turns `i+2` into two index
increments. The [linked checks](linked.py) passed at the original and
`+$0200` origins. The 175-byte QR_1D path saved 2,975–3,323 cycles across
the tested layouts and screen alignments.

The standalone compatibility suite also shows a layout cost. At `$2000`,
shortening QR_1D by 13 bytes moved SIEVE1899. Rotating its inner loop
would now add a page crossing to an incoming branch, so the
[layout selector](../../../../src/mir6502/loop_layout/cost.rs) declined
the rotation. The complete sieve routine took 14,385,032 cycles instead
of 14,204,892 (+1.27%). SIEVE1028 took 900 extra cycles. Both sieves
produced identical results in each comparison. In the standalone full
suite their cycle counts also stayed unchanged.
